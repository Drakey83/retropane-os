//! R689's parity walk (`cargo xtask parity-walk`): every organiser app
//! worked by one script the way a person works it, to prove from the log
//! which features carry out what they say.
//!
//! The script (`parity-walk.txt`) taps the words on the screen, types on
//! the on-screen keyboard and presses the D-pad. Run on the shell and the
//! apps here, it finds each tap's place from what is drawn, says which
//! rows of the parity sheets the walk's log must name (each app's own
//! marks, `rp_app::did`), and writes the taps as a recording. The same
//! recording is replayed by the emulator and by the X51v
//! (`RP_TODAY_PARITY_WALK`: records in RAM, no settings read or written),
//! and `tools/parity.py` raises the rows its log proves.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use rp_shell::{Action, Calibration, Input, Key, Shell, Target};

use crate::lookcheck::{SAMPLE_MS, SAMPLES, Z1, raw_for};

/// The script.
const SCRIPT: &str = include_str!("parity-walk.txt");
/// Where the recording is written (`RP_TODAY_REPLAY_FILE`).
pub const RECORDING: &str = "target/parity-walk-taps.txt";
/// The rows the walk's log must name, one a line (`Calendar w9 pen`).
pub const EXPECTED: &str = "target/parity-walk-expected.txt";
/// The longest pause (`RP_TODAY_REPLAY_GAP_MS`): the first tap's, for the
/// image's start.
pub const GAP_MS: u32 = 12_000;

struct Walk {
    shell: Shell,
    cal: Calibration,
    text: String,
    at_ms: u32,
    /// The rows named so far, `<app> <row> <way>`.
    seen: BTreeSet<String>,
    /// The app's name as Start opened it (the log's title may be a page's).
    n: u32,
}

/// The walk's clock ([`rp_today::replay::WALK_MINUTE`]), `at_ms` in.
fn set_clock(shell: &mut Shell, at_ms: u32) {
    let minute = rp_today::replay::WALK_MINUTE + i64::from(at_ms / 60_000);
    shell.set_year(2024);
    let _ = shell.set_time(rp_today::clock::time_at(minute));
}

/// Every text on the screen, with its box's middle, in drawing order.
type Texts = Vec<(String, (u16, u16))>;

impl Walk {
    fn new() -> Self {
        let mut shell = Shell::new(rp_today::shell_fonts(), crate::emu::today_icons(), true);
        shell.give_pics(crate::emu::preview_pics());
        shell.use_programs(true);
        crate::emu::empty_organiser(&mut shell);
        shell.start_tools(false);
        set_clock(&mut shell, 0);
        let mut w = Self {
            shell,
            cal: Calibration::X51V_DEFAULT,
            text: String::from(
                "# R689 parity walk (cargo xtask parity-walk): made from the script, not recorded\n",
            ),
            at_ms: 0,
            seen: BTreeSet::new(),
            n: 0,
        };
        w.texts();
        w
    }

    /// The shell's clock run on `ms`, its frames drawn, its log read.
    fn run(&mut self, ms: u32) {
        let mut f = Box::new(rp_draw::Frame::new());
        // (a step a tenth of a second: movements end by the clock)
        for _ in 0..ms.div_ceil(100) {
            self.at_ms += 100;
            set_clock(&mut self.shell, self.at_ms);
            let _ = self.shell.tick(self.at_ms);
            self.shell.frame(&mut f);
        }
        self.shell.settle();
        self.log();
    }

    fn log(&mut self) {
        let mut said = Vec::new();
        self.shell.take_log(|l| said.extend_from_slice(l));
        for line in String::from_utf8_lossy(&said).lines() {
            if std::env::var_os("RP_WALK_LOG").is_some() {
                eprintln!("   {line}");
            }
            self.seen.extend(marks(line));
        }
    }

    fn texts(&mut self) -> Texts {
        let mut f = Box::new(rp_draw::Frame::new());
        self.shell.frame(&mut f);
        let mut out = Vec::new();
        for (c, clip) in f.cmds_clipped() {
            if let rp_draw::Cmd::Text { text, .. } = *c {
                let r = c.bounds(&f).intersect(&clip);
                if r.w > 0 && r.h > 0 {
                    out.push((
                        String::from_utf8_lossy(f.text_of(text)).into_owned(),
                        (r.x + r.w / 2, r.y + r.h / 2),
                    ));
                }
            }
        }
        out
    }

    /// The word `want` on the screen: whole before in part, the one drawn
    /// last (on top) first; `nth` further back.
    fn find(&mut self, want: &str, nth: usize) -> Result<(u16, u16), String> {
        let t = self.texts();
        let whole = t.iter().rev().filter(|t| t.0 == want);
        let part = t.iter().rev().filter(|t| t.0 != want && t.0.contains(want));
        whole.chain(part).nth(nth).map(|t| t.1).ok_or_else(|| {
            let words: Vec<_> = t.iter().map(|t| t.0.as_str()).collect();
            format!(
                "\"{want}\" isn't on the screen, which says: {}",
                words.join(" | ")
            )
        })
    }

    fn act(&mut self, e: Input) {
        if let Action::OpenProgram(n) = self.shell.input(e) {
            let (day, intent, sys) = (
                self.shell.today_days(),
                self.shell.take_intent(),
                self.shell.system(),
            );
            rp_app::did::fresh();
            if let Some(p) = crate::emu::model_program(n, day, intent, sys) {
                self.shell.open_program(p);
            }
        }
    }

    /// The pen along `path` (one place: a tap; `held` samples there first).
    fn pen(&mut self, path: &[(u16, u16)], held: u32, wait: u32) {
        self.run(wait);
        for k in 0..held + path.len() as u32 - 1 {
            let (x, y) = path[(k.saturating_sub(held - 1)) as usize];
            let (rx, ry) = raw_for(&self.cal, x, y);
            let _ = writeln!(self.text, "R {} {rx} {ry} {Z1}", self.at_ms);
            self.act(if k == 0 {
                Input::PenDown { x, y }
            } else {
                Input::PenMove { x, y }
            });
            self.at_ms += SAMPLE_MS;
            set_clock(&mut self.shell, self.at_ms);
            let _ = self.shell.tick(self.at_ms);
        }
        let _ = writeln!(self.text, "R {} - - - - U", self.at_ms);
        let (x, y) = path[path.len() - 1];
        self.act(Input::PenUp { x, y });
        self.n += 1;
        self.run(100);
    }

    fn tap(&mut self, p: (u16, u16), wait: u32) {
        self.pen(&[p], SAMPLES, wait);
    }

    fn key(&mut self, name: &str) -> Result<(), String> {
        let (vk, k) = match name {
            "up" => (0x26, Key::Up),
            "down" => (0x28, Key::Down),
            "left" => (0x25, Key::Left),
            "right" => (0x27, Key::Right),
            "enter" => (0x0D, Key::Enter),
            "home" => (0xC4, Key::Home),
            "calendar" => (0xC1, Key::Calendar),
            "contacts" => (0xC2, Key::Contacts),
            "record" => (0xC5, Key::Record),
            _ => return Err(format!("no key \"{name}\"")),
        };
        self.run(300);
        let (x, z1) = rp_today::replay::KEY_MARK;
        let _ = writeln!(self.text, "R {} {x} {vk} {z1}", self.at_ms);
        self.at_ms += 1;
        let _ = writeln!(self.text, "R {} - - - - U", self.at_ms);
        self.act(Input::Key(k));
        self.n += 1;
        self.run(100);
        Ok(())
    }

    /// `words` on the on-screen keyboard, through Shift and the symbols.
    fn type_in(&mut self, words: &str) -> Result<(), String> {
        for b in words.bytes() {
            for first in [0u8, 1] {
                // the letters or symbols, then the case
                if self.shell.key_for(b).is_none() {
                    if let Some(r) = self.shell.key_for(first) {
                        self.tap(mid(r), 150);
                    }
                    if first == 0 && self.shell.key_for(b).is_none() {
                        // not there either: back to where it was, or a
                        // capital on the letters
                        let other =
                            b.is_ascii_alphabetic() && self.shell.key_for(b ^ 0x20).is_some();
                        if !other && let Some(r) = self.shell.key_for(0) {
                            self.tap(mid(r), 150);
                        }
                    }
                }
            }
            let r = self.shell.key_for(b).ok_or_else(|| {
                format!(
                    "the keyboard has no \"{}\" now (up: {})",
                    b as char,
                    self.shell.key_for(b'\n').is_some()
                )
            })?;
            self.tap(mid(r), 150);
        }
        Ok(())
    }

    fn step(&mut self, line: &str) -> Result<(), String> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let (what, nth) = match rest.rsplit_once(" #") {
            Some((w, n)) if n.parse::<usize>().is_ok() => (w, n.parse::<usize>().unwrap() - 1),
            _ => (rest, 0),
        };
        let nums: Vec<u16> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
        match word {
            "open" => {
                let r = self.shell.rect_of(Target::Start);
                self.tap(mid(r), 1_500);
                let i = (0..Shell::menu_entries(true, false))
                    .find(|&i| self.shell.menu_label(i) == rest)
                    .ok_or(format!("Start has no {rest}"))?;
                let r = self.shell.rect_of(Target::Menu(i));
                self.tap(mid(r), 1_000);
                if !self.shell.program_open() {
                    return Err(format!("Start's {rest} opened no program"));
                }
                self.run(3_000);
            }
            "tap" => {
                self.run(500);
                let p = self.find(what, nth)?;
                self.tap(p, 100);
            }
            "hold" => {
                self.run(500);
                let p = self.find(what, nth)?;
                self.pen(&[p], 120, 100);
            }
            // down the page to the word, then tapped
            "reach" => {
                self.run(500);
                for _ in 0..12 {
                    if self.find(what, nth).is_ok_and(|p| p.1 < 530) {
                        break;
                    }
                    self.step("drag 14 480 14 280")?;
                }
                let p = self.find(what, nth)?;
                self.tap(p, 300);
            }
            "at" if nums.len() == 2 => self.tap((nums[0], nums[1]), 600),
            "drag" if nums.len() == 4 => {
                let n = 24;
                let path: Vec<_> = (0..=n)
                    .map(|i| {
                        let at = |a: u16, b: u16| {
                            (i32::from(a) + (i32::from(b) - i32::from(a)) * i / n) as u16
                        };
                        (at(nums[0], nums[2]), at(nums[1], nums[3]))
                    })
                    .collect();
                self.pen(&path, 3, 600);
                self.run(800);
            }
            "more" => self.tap(mid(rp_app::menu::MORE), 600),
            "left" => self.tap((80, 620), 600),
            "right" => self.tap((400, 620), 600),
            "close" => {
                let r = self.shell.rect_of(Target::CloseApp);
                self.tap(mid(r), 1_000);
                self.run(1_000);
            }
            "type" => self.type_in(rest)?,
            "done" => {
                let r = self.shell.key_for(b'\n').ok_or("no keyboard is up")?;
                self.tap(mid(r), 300);
            }
            "key" => {
                for k in rest.split(' ') {
                    self.key(k)?;
                }
            }
            "wait" if nums.len() == 1 => self.run(u32::from(nums[0])),
            "want" => {
                self.run(300);
                let mut parts = rest.split(' ');
                let app = parts.next().unwrap_or_default();
                let lost: Vec<_> = parts
                    .filter(|r| {
                        let head = format!("{app} {r} ");
                        !self.seen.iter().any(|s| s.starts_with(&head))
                    })
                    .collect();
                if !lost.is_empty() {
                    let named: Vec<_> = self
                        .seen
                        .iter()
                        .filter_map(|s| s.strip_prefix(app))
                        .collect();
                    return Err(format!(
                        "{app} never named {}; it named{}",
                        lost.join(" "),
                        named.join(",")
                    ));
                }
            }
            "show" => {
                let t: Vec<_> = self
                    .texts()
                    .into_iter()
                    .map(|(t, (x, y))| format!("{t} ({x},{y})"))
                    .collect();
                eprintln!("-- {}", t.join(" | "));
            }
            _ => return Err("not a step".into()),
        }
        Ok(())
    }
}

/// The rows a run-log line names, `<app> <row> <way>` each.
fn marks(line: &str) -> Vec<String> {
    // "program: Notes: did w1 pen, ..." or, as the keyboard is done with,
    // "keyboard: DONE to Notes, down 425,574 up 425,574: did w1 typed; ..."
    let said = line
        .split_once("program: ")
        .and_then(|(_, l)| l.split_once(": "))
        .or_else(|| {
            let (_, l) = line.split_once("keyboard: ")?;
            let (app, l) = l.split_once(" to ")?.1.split_once(", down ")?;
            Some((app, l))
        });
    said.and_then(|(app, words)| Some((app, words.split_once("did ")?.1)))
        .map(|(app, m)| {
            m.split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .split(", ")
                .map(|m| format!("{app} {m}"))
                .collect()
        })
        .unwrap_or_default()
}

/// A replay's log against the rows the walk named on the PC.
pub fn judge(root: &Path, log: &str) -> Result<(), String> {
    let p = root.join(EXPECTED);
    let want = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let got: BTreeSet<String> = log.lines().flat_map(marks).collect();
    let lost: Vec<&str> = want.lines().filter(|w| !got.contains(*w)).collect();
    if !lost.is_empty() {
        return Err(format!(
            "{} of {} rows not in the log: {}",
            lost.len(),
            want.lines().count(),
            lost.join(", ")
        ));
    }
    eprintln!(
        "    parity walk OK: all {} rows in the log",
        want.lines().count()
    );
    Ok(())
}

fn mid(r: rp_draw::Rect) -> (u16, u16) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// `script` walked: the recording and the rows its log names.
fn walk(script: &str) -> Result<(String, BTreeSet<String>, u32, u32), String> {
    let mut w = Walk::new();
    w.run(GAP_MS);
    for (i, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        w.step(line)
            .map_err(|e| format!("parity-walk.txt:{}: {line}: {e}", i + 1))?;
    }
    // Start's last entry: back to the loader, the log written
    let r = w.shell.rect_of(Target::Start);
    w.tap(mid(r), 2_000);
    let last = Shell::menu_entries(true, false) - 1;
    let r = w.shell.rect_of(Target::Menu(last));
    w.tap(mid(r), 1_500);
    Ok((w.text, w.seen, w.n, w.at_ms))
}

/// `cargo xtask parity-walk`: the recording and the rows it must prove.
pub fn make(root: &Path) -> Result<(), String> {
    let (text, seen, taps, ms) = walk(SCRIPT)?;
    let put = |name: &str, t: &str| {
        let p = root.join(name);
        std::fs::write(&p, t).map_err(|e| format!("{}: {e}", p.display()))
    };
    put(RECORDING, &text)?;
    let rows: Vec<&str> = seen.iter().map(String::as_str).collect();
    put(EXPECTED, &(rows.join("\n") + "\n"))?;
    let mut ids: Vec<&str> = rows
        .iter()
        .map(|r| r.rsplit_once(' ').map_or(*r, |(id, _)| id))
        .collect();
    ids.dedup();
    eprintln!(
        "parity walk: {taps} taps and keys, {} minutes, {} rows named ({RECORDING}, {EXPECTED})",
        ms.div_ceil(60_000),
        ids.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script walks to its end on the shell and the apps as they are:
    /// a word moved off a screen, or a feature gone quiet, fails here and
    /// not on the X51v.
    #[test]
    fn the_parity_walk_reaches_every_row_it_claims() {
        // `RP_WALK=<file>`: another script, to write a step by its screens
        let own = std::env::var("RP_WALK").map(|f| std::fs::read_to_string(f).unwrap());
        let (text, seen, taps, ms) = walk(own.as_deref().unwrap_or(SCRIPT)).unwrap();
        assert!(text.lines().count() > 2);
        let rows: Vec<_> = seen.iter().map(String::as_str).collect();
        eprintln!("{taps} taps, {ms} ms: {}", rows.join(", "));
    }
}
