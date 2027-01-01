//! R185's look check, run with no one watching (sheet
//! `docs/research/sheets/r185-look-check-unattended.md`, approval
//! 2026-11-06): a touch recording made from the shell's own layout, and
//! the run log's verdict.
//!
//! The recording is the path a person would tap, found by driving the
//! shell itself on the PC with the device's settings (the Appearance row
//! moves with the places kept): Weather, then three times Menu,
//! Appearance (Auto, Light, Dark in turn, so the setting ends where it
//! began), back, and every page; then Today, Start, Back to loader. Each
//! tap's screen point goes back to the touch panel's raw readings through
//! the X51v's default alignment (the image's, unless aligned in the run).

use std::fmt::Write as _;
use std::path::Path;

use rp_draw::Rect;
use rp_shell::Calibration;
use rp_shell::{Action, Input, Screen, Shell, Target};

/// The alignment's fixed point (`rp_touch_cal::ONE`).
const ONE: i32 = 1 << 16;

/// Where the device's recording is written (under the repo: the image's
/// build reads it there, `RP_TODAY_REPLAY_FILE`), made with the device's
/// settings.
pub const RECORDING: &str = "target/look-check-taps.txt";
/// The emulator's, made with the default settings (its card holds none).
pub const RECORDING_EMU: &str = "target/look-check-taps-emu.txt";

/// The longest pause the replay keeps between taps (the build's cap,
/// `RP_TODAY_REPLAY_GAP_MS`): the first tap waits this for the image's
/// start (icon pack, pages).
pub const GAP_MS: u32 = 12_000;

/// A tap's samples: one every 7 ms as the panel gives them while pressed.
pub(crate) const SAMPLES: u32 = 12;
pub(crate) const SAMPLE_MS: u32 = 7;
/// The pressure reading a light tap gives (the taps: 1,100-1,900).
pub(crate) const Z1: u16 = 1_450;

/// Raw readings (`rx`, `ry`) that `cal` maps to screen point (`x`, `y`):
/// the inverse of its affine map, rounded.
pub(crate) fn raw_for(cal: &Calibration, x: u16, y: u16) -> (u16, u16) {
    let one = f64::from(ONE);
    let (a, b, c) = (
        f64::from(cal.a) / one,
        f64::from(cal.b) / one,
        f64::from(cal.c) / one,
    );
    let (d, e, f) = (
        f64::from(cal.d) / one,
        f64::from(cal.e) / one,
        f64::from(cal.f) / one,
    );
    let (sx, sy) = (f64::from(x) - c, f64::from(y) - f);
    let det = a * e - b * d;
    let rx = (sx * e - b * sy) / det;
    let ry = (a * sy - d * sx) / det;
    (
        rx.round().clamp(0.0, 4095.0) as u16,
        ry.round().clamp(0.0, 4095.0) as u16,
    )
}

/// The recording being made, and the shell it is checked on.
struct Script {
    shell: Shell,
    cal: Calibration,
    text: String,
    at_ms: u32,
    taps: u32,
    /// Where the shell's clock was last run to ([`Script::run_clock`]).
    clock: u32,
}

impl Script {
    /// Taps target `t` (its centre) after `wait_ms`, on the shell and into
    /// the recording: what the shell did.
    /// The shell's clock run on to where the script is, a refresh at a
    /// time (the carousel's swoops are timed; `settle` ends only pages'
    /// arrivals and scrolls).
    fn run_clock(&mut self) {
        let mut f = rp_draw::Frame::new();
        let from = self.clock;
        for t in (from..self.at_ms).step_by(16) {
            let _ = self.shell.tick(t);
            self.shell.frame(&mut f);
        }
        self.clock = self.at_ms;
    }

    fn tap(&mut self, t: Target, wait_ms: u32) -> Action {
        let r = self.shell.rect_of(t);
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        let (rx, ry) = raw_for(&self.cal, x, y);
        assert_eq!(
            self.cal.to_screen(rx, ry, (rp_shell::W, rp_shell::H)),
            (x, y),
            "the raw point maps back to the tap"
        );
        self.at_ms += wait_ms;
        for _ in 0..SAMPLES {
            let _ = writeln!(self.text, "R {} {rx} {ry} {Z1}", self.at_ms);
            self.at_ms += SAMPLE_MS;
        }
        let _ = writeln!(self.text, "R {} - - - - U", self.at_ms);
        self.taps += 1;
        self.shell.input(Input::PenDown { x, y });
        let act = self.shell.input(Input::PenUp { x, y });
        self.shell.settle();
        act
    }

    /// A drag (or with `n` 0 a tap) written into the recording only, for a
    /// screen the model can't show (a program the device hosts).
    fn record_drag(&mut self, a: (u16, u16), b: (u16, u16), n: u32, wait_ms: u32) {
        self.record_drag_on(a, b, n, wait_ms, "Program");
    }

    /// [`Self::record_drag`] on a screen that isn't a program's.
    fn record_drag_on(&mut self, a: (u16, u16), b: (u16, u16), n: u32, wait_ms: u32, screen: &str) {
        let lerp = |i: u32| {
            let t = f64::from(i) / f64::from(n.max(1));
            let at =
                |p: u16, q: u16| (f64::from(p) + (f64::from(q) - f64::from(p)) * t).round() as u16;
            (at(a.0, b.0), at(a.1, b.1))
        };
        self.at_ms += wait_ms;
        for (x, y) in [a, a, a].into_iter().chain((1..=n).map(lerp)).chain([b, b]) {
            let (rx, ry) = raw_for(&self.cal, x, y);
            let _ = writeln!(self.text, "R {} {rx} {ry} {Z1}", self.at_ms);
            self.at_ms += SAMPLE_MS;
        }
        self.ends_on(a, n + 5, screen);
        let _ = writeln!(self.text, "R {} - - - - U", self.at_ms);
        self.taps += 1;
    }

    /// The screen a stroke the X51v's log names must end on (R800), beside
    /// the recording: the model and the device on different screens is a
    /// failed run, not a slow program.
    fn ends_on(&mut self, a: (u16, u16), samples: u32, screen: &str) {
        if samples >= STROKE_SAID {
            let (rx, ry) = raw_for(&self.cal, a.0, a.1);
            let _ = writeln!(self.text, "{STROKE} {samples} ({rx}, {ry}) {screen}");
        }
    }

    /// A drag from `a` to `b` in `n` moving samples after `wait_ms`, the pen
    /// landing and lifting still as a person's does (three samples at the
    /// start, two at the end), on the shell and into the recording. Whether
    /// the drag changed what the shell draws.
    fn drag(&mut self, a: (u16, u16), b: (u16, u16), n: u32, wait_ms: u32) -> bool {
        let lerp = |i: u32| {
            let t = f64::from(i) / f64::from(n.max(1));
            let at =
                |p: u16, q: u16| (f64::from(p) + (f64::from(q) - f64::from(p)) * t).round() as u16;
            (at(a.0, b.0), at(a.1, b.1))
        };
        let path: Vec<(u16, u16)> = [a, a, a]
            .into_iter()
            .chain((1..=n).map(lerp))
            .chain([b, b])
            .collect();
        self.at_ms += wait_ms;
        for &(x, y) in &path {
            let (rx, ry) = raw_for(&self.cal, x, y);
            let _ = writeln!(self.text, "R {} {rx} {ry} {Z1}", self.at_ms);
            self.at_ms += SAMPLE_MS;
        }
        let lift = self.at_ms;
        self.taps += 1;
        let mut f = rp_draw::Frame::new();
        self.shell.frame(&mut f);
        self.shell.input(Input::PenDown { x: a.0, y: a.1 });
        let mut moved = false;
        for &(x, y) in &path[1..] {
            self.shell.input(Input::PenMove { x, y });
            let mut f = rp_draw::Frame::new();
            self.shell.frame(&mut f);
            moved |= !f.dirty().is_empty();
        }
        // (the screen as the pen lifts, before the shell acts on it: the
        // device's line is written there)
        let on = format!("{:?}", self.shell.screen());
        self.ends_on(a, path.len() as u32, &on);
        let _ = writeln!(self.text, "R {lift} - - - - U");
        self.shell.input(Input::PenUp { x: b.0, y: b.1 });
        self.shell.settle();
        moved
    }

    fn expect(&self, s: Screen, step: &str) -> Result<(), String> {
        if self.shell.screen() == s {
            Ok(())
        } else {
            Err(format!(
                "look-replay: after {step} the shell is on {:?}, not {s:?}",
                self.shell.screen()
            ))
        }
    }
}

/// Makes a recording at `out` from the shell's layout and Weather
/// settings `set` (the device's: `local/weather-settings.bin`, the relay's
/// copy, which places the Appearance row; `None`: the defaults), checking
/// every step on the shell. Returns the taps and the looks gone through.
pub fn recording(root: &Path, set: Option<&[u8]>, out: &str) -> Result<(u32, Vec<bool>), String> {
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    if let Some(set) = set {
        shell.settings_from_card(set);
    }
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# R185 look check (cargo xtask look-replay): made from the shell's layout, not recorded\n",
        ),
        at_ms: 0,
        taps: 0,
        clock: 0,
    };
    s.expect(Screen::Today, "the start")?;
    s.tap(Target::Hero, GAP_MS);
    s.expect(Screen::Weather, "the hero")?;
    let mut looks = vec![s.shell.light()];
    for round in 0..3 {
        // Menu opens the band's menu (R469); its Settings row.
        // the band's three-dot key opens its menu (R412)
        s.tap(Target::More, 4_000);
        let n = s.shell.weather_actions().1;
        s.tap(Target::MoreItem(n), 1_500);
        s.expect(Screen::WeatherSettings, "Menu, Settings")?;
        let row = s
            .shell
            .appearance_row()
            .ok_or("look-replay: no Appearance row on Weather settings")?;
        s.tap(row, 2_500);
        s.tap(Target::SoftLeft, 2_500);
        s.expect(Screen::Weather, "back from settings")?;
        looks.push(s.shell.light());
        // Every page in the new look; Radar's map and rain take longest.
        for (tab, wait) in [(1u8, 2_500u32), (2, 2_500), (3, 2_500), (0, 5_000)] {
            s.tap(Target::Tab(tab), wait);
            if s.shell.weather_page().0 != tab {
                return Err(format!("look-replay: round {round}: tab {tab} not shown"));
            }
        }
    }
    s.tap(Target::Back, 3_000);
    s.expect(Screen::Today, "back to Today")?;
    s.tap(Target::Start, 2_500);
    let last = Shell::menu_entries(true, true) - 1;
    if s.tap(Target::Menu(last), 1_500) != Action::BackToLoader {
        return Err("look-replay: the Start menu's last entry isn't Back to loader".into());
    }
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok((s.taps, looks))
}

/// R914 and R922's unattended run (`cargo xtask fix-replay`), made from the
/// shell's layout and checked on it: Weather in the light look, its first
/// page left at rest (the image's word probe reads its words), then
/// Calendar from Today's panel, its Agenda tab, Today, Agenda again (the
/// foot probe reads its bottom rows), Weather's look put back as it was,
/// Start, Back to loader. Calendar is its own program: its tabs are tapped
/// where its layout puts them ([`rp_app::kit::foot_tab`]).
pub fn fix_recording(root: &Path, set: Option<&[u8]>, out: &str) -> Result<Vec<String>, String> {
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    if let Some(set) = set {
        shell.settings_from_card(set);
    }
    // as `recording`'s (its look steps proven on the X51v): the model
    // only places the taps
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# R914/R922 fix replay (cargo xtask fix-replay): made from the shell's layout, not recorded\n",
        ),
        at_ms: 0,
        taps: 0,
        clock: 0,
    };
    let mut said = Vec::new();
    // the light look held by the build (RP_TODAY_HOLD_LIGHT), never
    // chosen or saved: the setting untouched
    s.shell
        .set_appearance(rp_weather::settings::Appearance::Light);
    s.expect(Screen::Today, "the start")?;
    s.tap(Target::Hero, GAP_MS);
    s.expect(Screen::Weather, "the hero")?;
    s.tap(Target::Tab(0), 2_500);
    said.push("Weather in the light look (held by the build), Now at rest 10 s".into());
    s.at_ms += 10_000;
    s.tap(Target::Back, 3_000);
    s.expect(Screen::Today, "back to Today")?;
    // Calendar is its own program on the device: its taps by position,
    // the model left on Today (where the device comes back to)
    let centre = |r: rp_draw::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let raw_tap = |s: &mut Script, (x, y): (u16, u16), wait: u32| {
        let (rx, ry) = raw_for(&s.cal, x, y);
        s.at_ms += wait;
        for _ in 0..SAMPLES {
            let _ = writeln!(s.text, "R {} {rx} {ry} {Z1}", s.at_ms);
            s.at_ms += SAMPLE_MS;
        }
        let _ = writeln!(s.text, "R {} - - - - U", s.at_ms);
        s.taps += 1;
    };
    let p = centre(s.shell.rect_of(Target::Agenda));
    raw_tap(&mut s, p, 2_500);
    said.push("Calendar from Today's panel".into());
    for (k, name) in [(1usize, "Agenda"), (0, "Today"), (1, "Agenda")] {
        let p = centre(rp_app::kit::foot_tab(5, k));
        raw_tap(&mut s, p, 6_000);
        said.push(format!("Calendar's {name} tab at {p:?}"));
    }
    let p = centre(s.shell.rect_of(Target::CloseApp));
    raw_tap(&mut s, p, 6_000);
    s.at_ms += 3_000;
    said.push("Calendar closed by its X".into());
    s.tap(Target::Start, 2_500);
    let last = Shell::menu_entries(true, true) - 1;
    if s.tap(Target::Menu(last), 1_500) != Action::BackToLoader {
        return Err("fix-replay: the Start menu's last entry isn't Back to loader".into());
    }
    said.push(format!("{} taps, {} s", s.taps, s.at_ms / 1000));
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(said)
}

/// The radio played with no one at the X51v (`cargo xtask radio-replay
/// <station>:<seconds>,...`): Start, Programs, its Music page, the record
/// (the app), the dial, then each station of Popular's list by its place on
/// it (0: the first), played that long; the dial again, so its own turning
/// is in the log; Start, Back to loader. Every sound is held at the owner's
/// test level by the build ([`rp_today`]'s unattended runs).
#[cfg(windows)]
pub fn radio_recording(root: &Path, plan: &str, out: &str) -> Result<Vec<String>, String> {
    let plan: Vec<(u32, u32)> = plan
        .split(',')
        .map(|p| {
            let (n, secs) = p.split_once(':')?;
            Some((n.parse().ok()?, secs.parse().ok()?))
        })
        .collect::<Option<_>>()
        .ok_or("usage: cargo xtask radio-replay <station>:<seconds>,<station>:<seconds>...")?;
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# the radio unattended (cargo xtask radio-replay): made from the layouts, not recorded\n",
        ),
        at_ms: 0,
        taps: 0,
        clock: 0,
    };
    let centre = |r: rp_draw::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let walk = crate::emu::radio_walk()?;
    // the start's own work first: the pack, the pages, the dock's link
    let mut wait = 20_000;
    for (at, rest) in walk.to_dial {
        s.record_drag(at, at, 0, wait);
        wait = rest;
    }
    s.at_ms += wait;
    let g = walk.dial;
    let mut said = Vec::new();
    let mut needle = 0i32;
    for &(n, secs) in &plan {
        let by = n as i32 - needle;
        let reach = i32::from(g.w / 2 / rp_app_music::tuner::TICK) - 2;
        if by.abs() > reach {
            return Err(format!(
                "radio-replay: station {n} is {by} from {needle}, past the dial's edge ({reach})"
            ));
        }
        // (past the tick's middle, away from the needle: the dial counts
        // whole ticks from it, so a tap to the left with the same pixel
        // added landed one station short on the X51v, today-0276)
        let x = i32::from(g.x + g.w / 2) + by * i32::from(rp_app_music::tuner::TICK) + by.signum();
        s.record_drag((x as u16, g.y + 70), (x as u16, g.y + 70), 0, 0);
        needle = n as i32;
        said.push(format!("station {n} at {} s, for {secs} s", s.at_ms / 1000));
        s.at_ms += secs * 1000;
    }
    let (l, r) = ((g.x + 60, g.y + 70), (g.right() - 60, g.y + 70));
    s.record_drag(r, l, 40, 0);
    s.record_drag(l, r, 40, 2_500);
    said.push("the dial turned both ways".into());
    s.record_drag(centre(rp_shell::START), centre(rp_shell::START), 0, 4_000);
    let last = Shell::menu_entries(true, true) - 1;
    let back = centre(s.shell.rect_of(Target::Menu(last)));
    s.record_drag(back, back, 0, 1_500);
    said.push(format!("{} taps, {} s", s.taps, s.at_ms / 1000));
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(said)
}

/// A drawn stroke: from, to, the ms between samples, its name.
type Stroke = ((u16, u16), (u16, u16), u32, &'static str);

/// R777's motion replay's recording (`cargo xtask motion-replay`): drags
/// a person makes, made from the shell's layout and checked on it: the
/// Weather app's Hourly, 10 Day and Now pages dragged up and down (fast,
/// slow, a flick), Today's screen dragged both ways, then Start, Back to
/// loader. Each drag's samples 7 ms apart as the panel gives them; the
/// image built with `RP_TODAY_REPLAY_REALTIME` feeds them at that pace
/// through the stylus's own wait. Returns the drags and what each moved.
pub fn motion_recording(root: &Path, set: Option<&[u8]>, out: &str) -> Result<Vec<String>, String> {
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    if let Some(set) = set {
        shell.settings_from_card(set);
    }
    // As the device runs it (os-0033 on the X51v: with no programs hosted
    // the model's Today swipes stayed on Today while the device's opened
    // the carousel, and every tap after them landed on it)
    shell.give_pics(crate::emu::preview_pics());
    shell.use_programs(true);
    crate::emu::empty_organiser(&mut shell);
    shell.start_tools(false);
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# R777 motion replay (cargo xtask motion-replay): made from the shell's layout, not recorded\n",
        ),
        at_ms: 0,
        taps: 0,
        clock: 0,
    };
    let mut said = Vec::new();
    s.expect(Screen::Today, "the start")?;
    // the strokes: fast (10 px a sample, ~1.4 px a ms), slow (4), a flick (25)
    let strokes: [Stroke; 4] = [
        ((240, 520), (240, 220), 30, "up, fast"),
        ((240, 220), (240, 520), 75, "down, slow"),
        ((240, 540), (240, 240), 12, "up, a flick"),
        ((240, 240), (240, 540), 30, "down, fast"),
    ];
    s.tap(Target::Hero, GAP_MS);
    s.expect(Screen::Weather, "the hero")?;
    let mut scrolled = false;
    for (tab, name) in [(1u8, "Hourly"), (2, "10 Day"), (0, "Now")] {
        s.tap(Target::Tab(tab), 2_500);
        if s.shell.weather_page().0 != tab {
            return Err(format!("motion-replay: tab {tab} not shown"));
        }
        for (a, b, n, how) in strokes {
            let before = s.shell.weather_page().1;
            let moved = s.drag(a, b, n, 1_500);
            let after = s.shell.weather_page().1;
            scrolled |= before != after;
            said.push(format!(
                "{name} {how}: scrolled {before} -> {after}{}",
                if moved { "" } else { ", nothing drawn" }
            ));
        }
    }
    if !scrolled {
        return Err("motion-replay: no drag scrolled a Weather page".into());
    }
    s.tap(Target::Back, 3_000);
    s.expect(Screen::Today, "back to Today")?;
    s.clock = s.at_ms;
    for (a, b, n, how) in [
        ((240, 500), (240, 200), 30, "up"),
        ((240, 200), (240, 500), 30, "down"),
        ((400, 400), (80, 400), 20, "left"),
        ((80, 400), (400, 400), 20, "right"),
    ] {
        let moved = s.drag(a, b, n, 2_000);
        s.at_ms += 1_500;
        s.run_clock();
        let screen = s.shell.screen();
        let carousel = s.shell.carousel_view().is_some();
        said.push(format!(
            "Today {how}: {}, on {screen:?}{}",
            if moved { "drawn" } else { "nothing drawn" },
            if carousel { ", the carousel open" } else { "" }
        ));
        if carousel {
            // its left softkey, Today
            s.tap(Target::SoftLeft, 0);
            s.at_ms += 1_500;
            s.run_clock();
        } else if screen != Screen::Today {
            s.tap(Target::Back, 3_000);
        }
        if s.shell.carousel_view().is_some() {
            return Err(format!(
                "motion-replay: the carousel stayed open after Today {how}"
            ));
        }
    }
    s.expect(Screen::Today, "Today at the end")?;
    // K9 (kit os-0032): the volume sheet's drag, its level ending near 5%
    // (the test level), and each of Today's cards in turn, the Music card
    // among them.
    s.tap(Target::Volume, 2_500);
    let t = rp_shell::volume::TRACK;
    let (y, x0) = (t.y + t.h / 2, t.x);
    let at = |pct: u16| x0 + t.w * pct / 100;
    let moved = s.drag((at(75), y), (at(5), y), 40, 1_500);
    said.push(format!(
        "volume drag 75% -> 5%: {}, level {}",
        if moved { "drawn" } else { "nothing drawn" },
        s.shell.volume_level_now()
    ));
    if s.shell.volume_level_now() > 10 {
        return Err(format!(
            "motion-replay: the volume drag left the level at {} (wanted about 5)",
            s.shell.volume_level_now()
        ));
    }
    s.tap(Target::Volume, 1_500);
    s.expect(Screen::Today, "the volume sheet closed")?;
    for k in 0..8 {
        s.tap(Target::Cards, 2_500);
        said.push(format!("Today's next card ({k})"));
    }
    s.expect(Screen::Today, "Today after the cards")?;
    // the Music app itself (K9, the owner): opened from Start, its list
    // dragged up, down and flicked, then back
    s.tap(Target::Start, 2_500);
    let music = (0..Shell::menu_entries(true, false))
        .find(|&i| s.shell.menu_label(i) == "Music")
        .ok_or("motion-replay: Start has no Music")?;
    // (the model hosts no program: the shell asks for Music's and the
    // device opens it, so the strokes and the back tap go into the
    // recording only, the model staying on Today as the device returns to)
    if !matches!(s.tap(Target::Menu(music), 4_000), Action::OpenProgram(_)) {
        return Err("motion-replay: Start's Music didn't ask for its program".into());
    }
    // Music opens on Now Playing, where nothing scrolls (os-0036's replay:
    // its drags made no frames, so the verdict never saw the list): its
    // Songs tab first, the list the user dragged
    let songs = rp_app::kit::foot_tab(5, 2);
    let (sx, sy) = (songs.x + songs.w / 2, songs.y + songs.h / 2);
    s.record_drag((sx, sy), (sx, sy), 0, 2_500);
    said.push("Music's Songs tab (the device's program)".into());
    for (a, b, n, how) in [
        ((240, 520), (240, 220), 30, "up"),
        ((240, 220), (240, 520), 30, "down"),
        ((240, 540), (240, 240), 12, "up, a flick"),
    ] {
        s.record_drag(a, b, n, 1_500);
        said.push(format!("Music {how} (the device's program)"));
    }
    // R813 (2026-12-15): a song started on Now Playing and its record
    // watched for ten seconds, then the Songs list dragged with the music
    // on, then the song paused (the dock under every list opens Now
    // Playing, R813)
    let dock = rp_app_music::library::DOCK;
    let playing = (dock.x + 160, dock.y + dock.h / 2);
    let key = rp_app_music::music_app::play_key();
    let key = (key.x + key.w / 2, key.y + key.h / 2);
    s.record_drag(playing, playing, 0, 1_500);
    s.record_drag(key, key, 0, 2_500);
    s.record_drag((sx, sy), (sx, sy), 0, 10_000);
    for (a, b, how) in [
        ((240, 520), (240, 220), "up"),
        ((240, 220), (240, 520), "down"),
    ] {
        s.record_drag(a, b, 60, 1_500);
        said.push(format!("Music {how} with a song playing"));
    }
    // Albums' row of sleeves (R813): dragged slowly, flicked each way, its
    // turning after the finger watched, with the song playing
    let albums = rp_app_music::library::tab_rect(0);
    let albums = (albums.x + albums.w / 2, albums.y + albums.h / 2);
    s.record_drag(albums, albums, 0, 3_000);
    for (a, b, n, how) in [
        ((400, 200), (80, 200), 60, "left, slowly"),
        ((400, 200), (200, 200), 12, "left, a flick"),
        ((80, 200), (280, 200), 12, "right, a flick"),
        ((240, 480), (240, 380), 40, "its songs up"),
    ] {
        s.record_drag(a, b, n, 2_000);
        said.push(format!("Music's albums {how}"));
    }
    s.record_drag(playing, playing, 0, 1_500);
    s.record_drag(key, key, 0, 2_500);
    said.push("Music's record watched for ten seconds, its song paused after".into());
    let back = s.shell.rect_of(Target::Back);
    s.record_drag(
        (back.x + back.w / 2, back.y + back.h / 2),
        (back.x + back.w / 2, back.y + back.h / 2),
        0,
        3_000,
    );
    s.expect(Screen::Today, "back from Music")?;
    // M5 and K10 (2026-12-15): every program Start opens, twice round. The
    // first round loads each and leaves it warm or frozen; the second
    // opens each from warm (M5's proof, the switch logged), and enough of
    // them overflow the frozen store so pictures go to the card and come
    // back (K10's proof, the log's "frozen:" lines). Each opening is the
    // device's: the model stays on Today, so the back tap goes into the
    // recording only.
    let back = s.shell.rect_of(Target::Back);
    let rows: Vec<(u8, String)> = (0..Shell::menu_entries(true, false))
        .map(|i| (i, s.shell.menu_label(i).to_string()))
        .filter(|(_, l)| rp_today::program::PROGRAMS.iter().any(|(n, _)| n == l))
        .collect();
    if rows.len() < 4 {
        return Err(format!(
            "motion-replay: Start opens only {} programs",
            rows.len()
        ));
    }
    for round in ["first", "warm"] {
        for (i, label) in &rows {
            s.tap(Target::Start, 2_500);
            if !matches!(s.tap(Target::Menu(*i), 5_000), Action::OpenProgram(_)) {
                return Err(format!(
                    "motion-replay: Start's {label} didn't ask for its program"
                ));
            }
            // K9 (2026-12-15: Calendar's drag): its agenda list dragged on
            // purpose at its first opening, six strokes up and down over its
            // rows (228-550 on the X51v), ~120 samples each: about 5 s, ~150
            // frames, a measured line every run (the drags before were the
            // back press, taken by the list as a half-second drag and
            // sometimes not logged; a later opening from Start met a menu
            // one entry longer on the device and opened Notes,
            // os-0037-paging-27)
            if round == "first" && label == "Calendar" {
                // Calendar opens on its Home board (no list): its Agenda tab
                // first, the 3D-composed list (os-0037-paging-36: strokes on
                // Home drew one 2D frame each), and Home's tab after, so the
                // Back below leaves the app as in every other round
                let tab = |i: usize| {
                    let r = rp_app::kit::foot_tab(5, i);
                    (r.x + r.w / 2, r.y + r.h / 2)
                };
                s.record_drag(tab(1), tab(1), 0, 1_500);
                for k in 0..6 {
                    let (a, b) = if k % 2 == 0 {
                        ((240, 520), (240, 270))
                    } else {
                        ((240, 270), (240, 520))
                    };
                    s.record_drag(a, b, 120, if k == 0 { 1_500 } else { 300 });
                }
                s.record_drag(tab(0), tab(0), 0, 1_000);
                said.push("Calendar's agenda list dragged six times (~5 s)".into());
            }
            s.record_drag(
                (back.x + back.w / 2, back.y + back.h / 2),
                (back.x + back.w / 2, back.y + back.h / 2),
                0,
                3_000,
            );
            s.expect(Screen::Today, "back from a program")?;
            said.push(format!("{label} opened ({round} round) and back"));
        }
    }
    // R479: the task switcher over those programs, from the pull-down's row
    // (the X51v has the recorder's row above it): through the cards and
    // back, a flick, one closed to the side, the one in front opened.
    // The model has no program open, so into the recording only.
    let mid = |r: rp_draw::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let bar = mid(rp_shell::shade::BAR);
    let row = mid(rp_shell::shade::apps_key(true));
    s.record_drag(bar, bar, 0, 2_500);
    s.record_drag(row, row, 0, 2_000);
    for (a, b, n, how) in [
        ((240, 150), (240, 500), 60, "through the cards"),
        ((240, 500), (240, 150), 60, "and back"),
        ((240, 200), (240, 420), 12, "a flick through"),
        ((140, 420), (400, 420), 16, "one flicked aside and closed"),
    ] {
        // (the switcher is over Today)
        s.record_drag_on(a, b, n, 2_000, "Today");
        said.push(format!("The task switcher: {how}"));
    }
    s.record_drag((240, 330), (240, 330), 0, 2_000);
    // R1197: up from the bar in that app: slowly into the open apps and
    // opened again, a short way and back, and flicked to Today.
    for (b, n, how) in [
        ((80, 440), 60, "slowly into the open apps"),
        ((240, 330), 0, "its card opened"),
        ((80, 570), 40, "a short way and back"),
        ((80, 420), 12, "flicked to Today"),
    ] {
        let a = if n == 0 { b } else { (80, 620) };
        // (it ends over Today, as every stroke of the switcher)
        s.record_drag_on(a, b, n, 2_500, "Today");
        said.push(format!("Up from the bar: {how}"));
    }
    s.tap(Target::Start, 2_500);
    let last = Shell::menu_entries(true, false) - 1; // Start's tools off, as on the card
    if s.tap(Target::Menu(last), 1_500) != Action::BackToLoader {
        return Err("motion-replay: the Start menu's last entry isn't Back to loader".into());
    }
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(said)
}

/// The lists dragged once their app's window has landed (`emu-apps`' last
/// part, [`crate::emu::lists`]): each opened from Start, left to land, then
/// dragged slowly up and down and flicked both ways, each flick left to
/// come to rest; Start, Back to loader. The apps dragged, as the log names
/// them (Videos only where Start has it).
pub fn lists_recording(root: &Path, out: &str) -> Result<Vec<&'static str>, String> {
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.give_pics(crate::emu::preview_pics());
    shell.use_programs(true);
    crate::emu::empty_organiser(&mut shell);
    shell.start_tools(false);
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# the lists' drags (cargo xtask emu-apps): made from the layouts, not recorded\n",
        ),
        at_ms: 0,
        taps: 0,
        clock: 0,
    };
    let mid = |r: rp_draw::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let back = mid(s.shell.rect_of(Target::Back));
    // the app, the tab its list is on, the rows' top and foot on screen
    // (Videos' list is the two rows under its film: R1111's `VIEW`, by
    // number, since not every branch has the app yet)
    let lists = [
        ("Contacts", None, (220, 520)),
        // (Songs, of the seven words under Now Playing, each as wide
        // as it is: about 157 to 221;
        // its rows end at 464, the bar and the tabs under them)
        (
            "Music",
            Some(rp_draw::Rect::new(180, 562, 20, 30)),
            (180, 440),
        ),
        ("Videos", None, (480, 572)),
    ];
    // the songs, the people and the films read first
    s.at_ms += 8_000;
    let mut said = Vec::new();
    for (app, tab, (top, foot)) in lists {
        let Some(row) =
            (0..Shell::menu_entries(true, false)).find(|&i| s.shell.menu_label(i) == app)
        else {
            continue;
        };
        s.tap(Target::Start, 2_500);
        if !matches!(s.tap(Target::Menu(row), 2_000), Action::OpenProgram(_)) {
            return Err(format!("lists: Start's {app} didn't ask for its program"));
        }
        if let Some(t) = tab {
            s.record_drag(mid(t), mid(t), 0, 3_000);
        }
        let (a, b) = ((240, foot), (240, top));
        for (k, (from, to, n)) in [(a, b, 120), (b, a, 120), (a, b, 12), (b, a, 12)]
            .into_iter()
            .enumerate()
        {
            s.record_drag(from, to, n, if k == 0 { 5_000 } else { 3_500 });
        }
        s.record_drag(back, back, 0, 4_000);
        s.expect(Screen::Today, "back from a list")?;
        said.push(app);
    }
    s.tap(Target::Start, 3_000);
    let last = Shell::menu_entries(true, false) - 1; // Start's tools off, as on the card
    if s.tap(Target::Menu(last), 1_500) != Action::BackToLoader {
        return Err("lists: the Start menu's last entry isn't Back to loader".into());
    }
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(said)
}

/// `cargo xtask film-replay` (R1111): the Videos app walked unattended on
/// the X51v: opened from Start, its first two films played, sought by taps
/// and by a drag, one shown full, its bar brought in and left to go, played
/// there, and back; Today between, the app opened again (its film where it
/// was left), then the loader. Which films is the card's.
pub fn film_recording(root: &Path, set: Option<&[u8]>, out: &str) -> Result<Vec<String>, String> {
    use rp_app_videos::bar::{FULL, Key, PAGE};
    use rp_app_videos::{BAR, FULL_AT, ROW, VIEW};
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    if let Some(set) = set {
        shell.settings_from_card(set);
    }
    shell.give_pics(crate::emu::preview_pics());
    shell.use_programs(true);
    crate::emu::empty_organiser(&mut shell);
    shell.start_tools(false);
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# R1111 film replay (cargo xtask film-replay): made from the app's layout, not recorded\n",
        ),
        at_ms: 0,
        taps: 0,
        clock: 0,
    };
    let mut said = Vec::new();
    s.expect(Screen::Today, "the start")?;
    let videos = (0..Shell::menu_entries(true, false))
        .find(|&i| s.shell.menu_label(i) == "Videos")
        .ok_or("film-replay: Start has no Videos")?;
    let mid = |r: rp_draw::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let page = |k: Key| {
        let r = PAGE.rect(k);
        rp_draw::Rect::new(BAR.x + r.x, BAR.y + r.y, r.w, r.h)
    };
    // (the bar turned: its row `y` a column of the panel, its column `x` a
    // row from the foot)
    let turned = |k: Key| {
        let r = FULL.rect(k);
        let foot = FULL_AT.1 + FULL.size.0;
        rp_draw::Rect::new(FULL_AT.0 + r.y, foot - r.x - r.w, r.h, r.w)
    };
    let row = |k: u16| (VIEW.x + VIEW.w / 2, VIEW.y + k * ROW + ROW / 2);
    let back = mid(s.shell.rect_of(Target::Back));
    let open = |s: &mut Script, wait: u32| {
        s.tap(Target::Start, 2_500);
        match s.tap(Target::Menu(videos), wait) {
            Action::OpenProgram(_) => Ok(()),
            _ => Err("film-replay: Start's Videos didn't ask for its program".to_string()),
        }
    };
    open(&mut s, 11_000)?;
    said.push("Videos opened, 11 s for the films to be learned".into());
    for k in 0..2 {
        s.record_drag(row(k), row(k), 0, 10_000);
        said.push(format!("row {k}'s film played 10 s"));
        let seek = page(Key::Seek);
        for part in [3u16, 1] {
            let at = (seek.x + seek.w * part / 4, seek.y + 8);
            s.record_drag(at, at, 0, 4_000);
        }
        let y = seek.y + 8;
        s.record_drag((seek.x + 20, y), (seek.x + seek.w - 60, y), 200, 5_000);
        said.push("sought to three quarters, to one, and by a drag".into());
    }
    s.record_drag(mid(page(Key::Whole)), mid(page(Key::Whole)), 0, 10_000);
    for _ in 0..3 {
        s.record_drag((180, 320), (180, 320), 0, 6_000);
    }
    let seek = turned(Key::Seek);
    s.record_drag((180, 320), (180, 320), 0, 1_000);
    let (x, foot) = (seek.x + 8, seek.y + seek.h);
    s.record_drag((x, foot - 20), (x, seek.y + 60), 200, 6_000);
    s.record_drag((180, 320), (180, 320), 0, 1_000);
    s.record_drag(mid(turned(Key::Whole)), mid(turned(Key::Whole)), 0, 5_000);
    said.push("full screen 10 s, its bar in and out three times, a drag, and out".into());
    // (near its start again, so it still plays when Videos is back)
    let seek = page(Key::Seek);
    let at = (seek.x + seek.w / 8, seek.y + 8);
    s.record_drag(at, at, 0, 4_000);
    s.record_drag(back, back, 0, 15_000);
    s.expect(Screen::Today, "back from Videos")?;
    open(&mut s, 8_000)?;
    // (raw, as the app's own touches: no program is open in this script)
    let x = mid(rp_shell::CAPTION_X);
    s.record_drag(x, x, 0, 3_000);
    said.push("minimized for 15 s, its film heard on; Videos again; closed by its X".into());
    s.tap(Target::Start, 2_500);
    let last = Shell::menu_entries(true, false) - 1;
    if s.tap(Target::Menu(last), 1_500) != Action::BackToLoader {
        return Err("film-replay: the Start menu's last entry isn't Back to loader".into());
    }
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(said)
}

/// The ring's Games page walked with no one at the X51v (`cargo xtask
/// games-replay`): opened from Today's Games key, three games tapped among
/// the small ones, every game shown and scrolled slowly and flicked, one
/// tapped there; Today, and the page again by a swipe. Then the loader. Its
/// log has every page's time and every movement's frames.
pub fn games_recording(root: &Path, out: &str) -> Result<(), String> {
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.give_pics(crate::emu::preview_pics());
    shell.use_programs(true);
    crate::emu::empty_organiser(&mut shell);
    shell.start_tools(false);
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# the Games page (cargo xtask games-replay): made from the layout, not recorded\n",
        ),
        at_ms: 14_000, // the cards' games found first
        taps: 0,
        clock: 0,
    };
    let (foot, all, first) = ((80, 620), (410, 528), (88, 180));
    for round in 0..2 {
        if round == 0 {
            s.record_drag((422, 559), (422, 559), 0, 0);
        } else {
            s.record_drag((410, 300), (70, 300), 12, 4_000);
        }
        for (k, x) in [66, 148, 230].into_iter().enumerate() {
            let wait = if k == 0 { 5_000 } else { 2_500 };
            s.record_drag((x, 528), (x, 528), 0, wait);
        }
        s.record_drag(all, all, 0, 2_500);
        for (from, to, n) in [
            (480, 200, 90),
            (200, 480, 90),
            (480, 200, 10),
            (200, 480, 10),
        ] {
            s.record_drag((240, from), (240, to), n, 2_500);
        }
        s.record_drag(first, first, 0, 2_500);
        s.record_drag(foot, foot, 0, 3_000);
    }
    s.tap(Target::Start, 4_000);
    let last = Shell::menu_entries(true, false) - 1;
    if s.tap(Target::Menu(last), 1_500) != Action::BackToLoader {
        return Err("games-replay: the Start menu's last entry isn't Back to loader".into());
    }
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))
}

/// File Explorer changing a card and the Installer putting a program on it,
/// by themselves on the X51v (`cargo xtask files-replay`): in the folder
/// `0 RP test` that [`crate::emu::files_test_folder`] lays out, one folder
/// copied, one made, the copy moved into it, the first deleted after its
/// question, then the installer in it run. Then the loader; what the card
/// holds is read over USB.
pub fn files_recording(root: &Path, out: &str) -> Result<(), String> {
    use crate::emu::{files_box as tick, files_place, files_row as row, files_tool as tool};
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    shell.give_pics(crate::emu::preview_pics());
    shell.use_programs(true);
    crate::emu::empty_organiser(&mut shell);
    shell.start_tools(false);
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# File Explorer and the Installer (cargo xtask files-replay): made from the layout, not recorded\n",
        ),
        at_ms: 14_000,
        taps: 0,
        clock: 0,
    };
    let back = Rect::new(0, rp_today::H as u16 - 40, 160, 40);
    let menu = Shell::menu_entry(Shell::menu_row("File Explorer"));
    let deletes = rp_shell::delete_ask::key(0);
    let steps = [
        (rp_shell::START, 0),
        (menu, 1_500),
        (files_place(1), 5_000),
        (row(0), 4_000),
        // `1 from` copied into `2 to`
        (tick(0), 3_000),
        (tool(5, 0), 2_000),
        (row(1), 2_000),
        (tool(2, 0), 3_000),
        // `as` made: a, s, DONE
        (back, 45_000),
        (tool(5, 4), 3_000),
        (Rect::new(30, 500, 10, 16), 3_000),
        (Rect::new(78, 500, 10, 16), 1_500),
        (Rect::new(410, 566, 20, 16), 1_500),
        // the copy moved into it
        (row(1), 5_000),
        (tick(0), 3_000),
        (tool(5, 1), 2_000),
        (back, 2_000),
        (row(2), 3_000),
        (tool(2, 0), 3_000),
        // the first one deleted, after its question
        (back, 30_000),
        (tick(0), 3_000),
        (tool(5, 3), 2_000),
        (deletes, 6_000),
        // the installer, third now: opened, and its one key
        (row(2), 20_000),
        (rp_app_install::GO, 8_000),
        (rp_shell::START, 60_000),
        (
            Shell::menu_entry(Shell::menu_entries(true, false) - 1),
            2_000,
        ),
    ];
    for (r, wait) in steps {
        let at = (r.x + r.w / 2, r.y + r.h / 2);
        s.record_drag(at, at, 0, wait);
    }
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))
}

/// Today judging its own refreshes (`cargo xtask tear-replay`, R610; the
/// build's `RP_TODAY_TEAR`): its first tap waits while the image changes
/// Today's look back and forth by itself, then programs are opened from
/// Start and closed, twice each, then opened and pressed closed again
/// 0.1 to 0.6 s after the tap, so some presses end an opening part-way.
/// Then Start, Back to loader. About two and a half minutes.
pub fn tear_recording(root: &Path, set: Option<&[u8]>, out: &str) -> Result<Vec<String>, String> {
    let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
    if let Some(set) = set {
        shell.settings_from_card(set);
    }
    // (as `motion_recording`'s: as the device runs it)
    shell.give_pics(crate::emu::preview_pics());
    shell.use_programs(true);
    crate::emu::empty_organiser(&mut shell);
    shell.start_tools(false);
    let mut f = rp_draw::Frame::new();
    shell.frame(&mut f);
    let mut s = Script {
        shell,
        cal: Calibration::X51V_DEFAULT,
        text: String::from(
            "# R610 tear replay (cargo xtask tear-replay): made from the shell's layout, not recorded\n",
        ),
        at_ms: 0,
        taps: 0,
        clock: 0,
    };
    let mut said = Vec::new();
    let mid = |r: rp_draw::Rect| (r.x + r.w / 2, r.y + r.h / 2);
    let back = mid(s.shell.rect_of(Target::Back));
    let rows: Vec<(u8, String)> = (0..Shell::menu_entries(true, false))
        .map(|i| (i, s.shell.menu_label(i).to_string()))
        .filter(|(_, l)| ["Calendar", "Contacts", "Notes"].contains(&l.as_str()))
        .collect();
    if rows.len() != 3 {
        return Err(format!("tear-replay: Start has {rows:?} of the three"));
    }
    let open = |s: &mut Script, i: u8, wait: u32| -> Result<(), String> {
        s.expect(Screen::Today, "Today before an opening")?;
        s.tap(Target::Start, wait);
        match s.tap(Target::Menu(i), 1_000) {
            Action::OpenProgram(_) => Ok(()),
            a => Err(format!("tear-replay: Start's row {i} gave {a:?}")),
        }
    };
    let mut wait = TEAR_FIRST_MS;
    for round in 0..2 {
        for (i, _) in &rows {
            open(&mut s, *i, wait)?;
            wait = 2_000;
            s.record_drag(back, back, 0, if round == 0 { 4_000 } else { 2_000 });
        }
        said.push(format!("{} programs opened and closed", rows.len()));
    }
    for (k, ms) in [100, 200, 300, 400, 500, 600, 150, 250, 350, 450]
        .into_iter()
        .enumerate()
    {
        open(&mut s, rows[k % rows.len()].0, wait)?;
        s.record_drag(back, back, 0, ms);
        // Pressed before the opening began, it landed on Today and the
        // program is up: closed now (on Today the model says it does
        // nothing).
        s.at_ms += 1_500;
        s.tap(Target::Back, 0);
        s.expect(Screen::Today, "Back pressed on Today")?;
    }
    said.push("ten openings pressed closed again after 0.1 to 0.6 s".into());
    s.tap(Target::Start, 2_500);
    let last = Shell::menu_entries(true, false) - 1; // Start's tools off, as on the card
    if s.tap(Target::Menu(last), 1_500) != Action::BackToLoader {
        return Err("tear-replay: the Start menu's last entry isn't Back to loader".into());
    }
    said.push(format!("{} taps, {} s", s.taps, s.at_ms / 1000));
    let out = root.join(out);
    std::fs::write(&out, &s.text).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(said)
}

/// The tear replay's first tap: past the image's start (~20 s) and the
/// looks it changes by itself (22 to 37 s).
pub const TEAR_FIRST_MS: u32 = 40_000;
/// Where the tear replay's recording is written.
pub const TEAR_RECORDING: &str = "target/tear-taps.txt";

/// The fewest samples of a stroke the X51v's log names
/// (`ls.replay_stroke.0 >= 40`).
const STROKE_SAID: u32 = 40;
/// The comment before such a stroke's lift: its samples, its first raw
/// point and the screen it ends on.
pub const STROKE: &str = "# stroke";

/// Where the motion replay's recording is written.
pub const MOTION_RECORDING: &str = "target/motion-taps.txt";
/// R1111's film replay's recording (`cargo xtask film-replay`).
pub const FILM_RECORDING: &str = "target/film-taps.txt";
/// The Games page's recording (`cargo xtask games-replay`).
pub const GAMES_RECORDING: &str = "target/games-taps.txt";
/// The one [`files_recording`] writes.
pub const FILES_RECORDING: &str = "target/files-taps.txt";
/// R914/R922's fix replay's recording (`cargo xtask fix-replay`).
pub const FIX_RECORDING: &str = "target/fix-taps.txt";

/// `cargo xtask look-replay`: makes the recording and says what it taps.
pub fn make(root: &Path) -> Result<(), String> {
    let set = std::fs::read(root.join("local/weather-settings.bin")).ok();
    for (out, set) in [(RECORDING, set.as_deref()), (RECORDING_EMU, None)] {
        let (taps, looks) = recording(root, set, out)?;
        let names: Vec<&str> = looks
            .iter()
            .map(|&l| if l { "light" } else { "dark" })
            .collect();
        eprintln!(
            "    {out}: {taps} taps; the looks in turn: {}",
            names.join(", ")
        );
    }
    Ok(())
}

/// The run log's verdict on the look check: `Err` with the reason when a
/// pass saw the wrong look, a look wasn't judged right on every page, or
/// more than a tenth of the passes were unknown. Prints the summary.
pub fn judge(log: &str) -> Result<(), String> {
    let wrong: Vec<&str> = log
        .lines()
        .filter(|l| l.starts_with("LOOK WRONG"))
        .collect();
    let sum = log
        .lines()
        .find(|l| l.starts_with("look check: ") && l.contains(" wrong; "))
        .ok_or("no `look check:` summary (built without RP_TODAY_LOOK_CHECK?)")?;
    eprintln!("      {}", sum.trim_end());
    for l in &wrong {
        eprintln!("      {}", l.trim_end());
    }
    if !wrong.is_empty() || !sum.starts_with("look check: 0 wrong") {
        return Err(format!("the wrong look was shown: {}", sum.trim_end()));
    }
    // "right: dark on pages 0-3 [a, b, c, d], light on pages 0-3 [e, f, g, h]; N passes unknown"
    let nums = |after: &str| -> Option<Vec<u32>> {
        let i = sum.find(after)? + after.len();
        let j = sum[i..].find(']')? + i;
        sum[i..j]
            .split(',')
            .map(|n| n.trim().parse().ok())
            .collect()
    };
    let dark = nums("dark on pages 0-3 [").ok_or("summary unreadable")?;
    let light = nums("light on pages 0-3 [").ok_or("summary unreadable")?;
    let unknown: u32 = sum
        .split("; ")
        .last()
        .and_then(|t| t.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .ok_or("summary unreadable")?;
    if dark.iter().chain(&light).any(|&n| n == 0) {
        return Err(format!(
            "a page wasn't judged in both looks: {}",
            sum.trim_end()
        ));
    }
    let right: u32 = dark.iter().chain(&light).sum();
    if unknown * 10 > right + unknown {
        return Err(format!(
            "over a tenth of the passes unknown: {}",
            sum.trim_end()
        ));
    }
    Ok(())
}

/// Every frame's budget: 33 ms (30 fps).
pub const BUDGET_US: u32 = 33_000;
/// A single whole-screen change's (a look switch, a screen change): one
/// late frame up to ~45 ms (the ruling, 2026-11-10: a whole-screen frame
/// is ~40 ms of 2D engine work on the X51v whatever the caches do, the 4 x
/// 4 dither alone 18.9 ms).
pub const WHOLE_SCREEN_US: u32 = 45_000;
/// The screen's pixels: a frame that dithers this many changed it whole.
const SCREEN_PX: u32 = 480 * 640;

/// The worst frames a replay logged, us.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Worst {
    /// Of frames with nothing moving.
    pub still: u32,
    /// Of frames that move (scrolls, slides, the sky).
    pub moving: u32,
    /// Of single whole-screen changes over 33 ms (held to 45 ms).
    pub whole: u32,
}

/// The frame budget over the look check's replay (R171), the rule of
/// 2026-11-10: 33 ms (30 fps) for every frame, moving ones too, except a
/// single whole-screen change (the frame dithers the whole screen), allowed
/// up to 45 ms as one late frame: the frame right after it (the next frame
/// number) over 33 ms fails it. The folded line for a run of moving frames
/// like the last logged ("slow frames: N more while moving") is held to 33
/// ms. In the emulator the times are guest time, counted from instructions
/// (`-icount`, so a busy PC can't move them; on host time the same still
/// Radar frame read 20 ms idle and 68 ms beside a build, 2026-11-07); on
/// the X51v (`cargo xtask look-judge <card log>`) they are its own.
pub fn frame_budget(log: &str) -> Result<Worst, String> {
    let mut w = Worst::default();
    // The last whole-screen change let through: its frame number.
    let mut late: Option<u64> = None;
    for l in log.lines() {
        if let Some(t) = l.strip_prefix("slow frames: ") {
            let us: u32 = t
                .split("(worst ")
                .nth(1)
                .and_then(|t| t.split(' ').next())
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| format!("an unreadable slow-frames line: {l:?}"))?;
            w.moving = w.moving.max(us);
            if us > BUDGET_US {
                return Err(format!(
                    "moving frames over the {BUDGET_US} us budget: {l:?}"
                ));
            }
            continue;
        }
        let Some(t) = l.strip_prefix("slow frame ") else {
            continue;
        };
        // "slow frame N's service, us (...)" (R813, 8d1a1ff2) is the 3D
        // service's breakdown of a frame already timed on its own line, not
        // that line: read as it, its "N's" failed the run (os-slim,
        // 2026-12-21)
        if t.split(' ').next().is_some_and(|w| w.ends_with("'s")) {
            continue;
        }
        let no: u64 = t
            .split(' ')
            .next()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("an unreadable slow frame: {l:?}"))?;
        let us: u32 = l
            .split("ms")
            .nth(1)
            .and_then(|t| t.split(": ").nth(1))
            .and_then(|t| t.split(' ').next())
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("an unreadable slow frame: {l:?}"))?;
        let dithered: u32 = l
            .split(" px dithered")
            .next()
            .and_then(|t| t.rsplit(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        if us > BUDGET_US {
            let whole = dithered >= SCREEN_PX;
            let after_late = late.is_some_and(|n| no == n + 1);
            if !whole || us > WHOLE_SCREEN_US || after_late {
                return Err(format!(
                    "a frame over the {BUDGET_US} us budget{}: {l:?}",
                    if !whole {
                        " (not a whole-screen change)"
                    } else if after_late {
                        " (right after a late whole-screen change: one late frame allowed)"
                    } else {
                        " (a whole-screen change, over its 45,000 us)"
                    }
                ));
            }
            late = Some(no);
            w.whole = w.whole.max(us);
        } else if l.contains("(moving)") {
            w.moving = w.moving.max(us);
        } else {
            w.still = w.still.max(us);
        }
    }
    Ok(w)
}

/// A device run's card log judged as the emulator's look check is: the
/// verdict and the frame budget.
pub fn judge_file(path: &str) -> Result<(), String> {
    let log = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let verdict = judge(&log);
    let w = frame_budget(&log);
    eprintln!("look-judge {path}:");
    eprintln!("  verdict: {verdict:?}");
    eprintln!("  frame budget: {w:?}");
    verdict.and(w.map(|_| ()))
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_budget_fails_any_slow_frame_and_reports_the_worst_of_each() {
        let log = "slow frame 4 at 12622 ms: 16460 us (queueing)
slow frame 9 at 20000 ms (moving): 22368 us (queueing)
";
        let w = |still, moving, whole| Worst {
            still,
            moving,
            whole,
        };
        assert_eq!(frame_budget(log), Ok(w(16460, 22368, 0)));
        assert!(frame_budget("slow frame 5 at 1 ms: 33001 us (x)").is_err());
        assert!(frame_budget("slow frame 6 at 1 ms (moving): 33001 us (x)").is_err());
        assert_eq!(frame_budget("nothing"), Ok(w(0, 0, 0)));
    }

    /// The 3D service's breakdown of a slow frame (R813) is not a frame's
    /// time: skipped, and the frame's own line still judged (os-slim's
    /// emu-today run, 2026-12-21, failed on it).
    #[test]
    fn a_slow_frames_service_breakdown_is_not_read_as_a_frame() {
        let breakdown = "slow frame 38's service, us (keys, rows drawn, classes, into the ring, backdrop, the whole compose, objects placed, the 2D engine, the scene's lists): 0 0 0 0 0 0 0 0 0; the core set up 0 times so far, the list None\n";
        let w = |still, moving, whole| Worst {
            still,
            moving,
            whole,
        };
        assert_eq!(frame_budget(breakdown), Ok(w(0, 0, 0)));
        let both = format!("slow frame 38 at 1 ms: 16460 us (x)\n{breakdown}");
        assert_eq!(frame_budget(&both), Ok(w(16460, 0, 0)));
        assert!(
            frame_budget(&format!("slow frame 38 at 1 ms: 33001 us (x)\n{breakdown}")).is_err()
        );
    }

    /// The rule of 2026-11-10: 33 ms for frames that move, a single
    /// whole-screen change up to ~45 ms as one late frame.
    #[test]
    fn a_single_whole_screen_change_may_take_45_ms_and_a_moving_frame_33() {
        let f = |no: u32, us: u32, px: u32| {
            format!(
                "slow frame {no} at 40534 ms (moving): {us} us (queueing {us} us, wait 27 us, background true (69198 px), rows written 33 reused 228, 1 rects, {px} px dithered, 6423 command words, 78 commands drawn; 5 glyph atlases begun (0 evicted), 94 glyphs and 4 pictures uploaded)\n"
            )
        };
        // The look switch on the X51v (today-0082): 39,516 us, the screen.
        let switch = f(68, 39_516, 307_200);
        assert_eq!(
            frame_budget(&switch),
            Ok(Worst {
                still: 0,
                moving: 0,
                whole: 39_516
            })
        );
        assert!(frame_budget(&f(68, 45_000, 307_200)).is_ok());
        // Over 45 ms, even whole: fails (the return's 53,548 us).
        assert!(frame_budget(&f(153, 53_548, 307_200)).is_err());
        // A moving frame over 33 ms that isn't the whole screen: fails.
        assert!(frame_budget(&f(70, 33_001, 120_000)).is_err());
        // Two late whole-screen frames running: only one is allowed.
        assert!(frame_budget(&(f(80, 40_000, 307_200) + &f(81, 34_000, 307_200))).is_err());
        // Two whole-screen changes apart: each its own late frame.
        assert!(frame_budget(&(f(80, 40_000, 307_200) + &f(95, 41_000, 307_200))).is_ok());
        // The folded moving frames are held to 33 ms.
        let folded = |us| {
            format!(
                "slow frames: 114 more while moving, each like the one logged before it (worst {us} us)\n"
            )
        };
        assert_eq!(frame_budget(&folded(21_964)).map(|w| w.moving), Ok(21_964));
        assert!(frame_budget(&folded(33_001)).is_err());
    }

    #[test]
    fn the_verdict_needs_no_wrong_and_both_looks_on_every_page() {
        let ok = "look check: 0 wrong; right: dark on pages 0-3 [5, 6, 7, 8], light on pages 0-3 [1, 2, 3, 4]; 2 passes unknown (too few points agreeing)";
        assert_eq!(judge(ok), Ok(()));
        assert!(
            judge(&format!(
                "LOOK WRONG at 5 ms: x
{ok}"
            ))
            .is_err()
        );
        assert!(judge(&ok.replace("0 wrong", "1 wrong")).is_err());
        assert!(judge(&ok.replace("[1, 2, 3, 4]", "[1, 0, 3, 4]")).is_err());
        assert!(judge(&ok.replace("2 passes", "9 passes")).is_err());
        assert!(judge("nothing").is_err());
    }
    use super::*;

    /// Every screen point goes to raw readings that the image's default
    /// alignment maps back to that same point.
    #[test]
    fn raw_points_map_back_to_their_taps() {
        let cal = Calibration::X51V_DEFAULT;
        for y in (0..640).step_by(37) {
            for x in (0..480).step_by(29) {
                let (rx, ry) = raw_for(&cal, x, y);
                assert_eq!(cal.to_screen(rx, ry, (480, 640)), (x, y));
            }
        }
    }
}
