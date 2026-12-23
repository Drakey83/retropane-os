//! `cargo xtask hl-campaign`: the whole-campaign test (the roadmap's 7h4 and
//! 7h5, R734; design/hl-campaign-test.md). The owner's own play of Half-Life,
//! taped as he played it (R624's `.rpin`), replayed on the X51v with the
//! whole game running and timed frame by frame (`rp_port::bench`), then
//! added up map by map, chapter by chapter and for the campaign.
//!
//! - `cargo xtask hl-campaign build`: the bench build of the runner (its own
//!   files in `rp-bench` on the card, so the owner's Game Mode kit in
//!   `rp-xash` is never touched) and its modules, linked for the bare pool,
//!   with the commands that put them on the card.
//! - `cargo xtask hl-campaign run [tape ...]`: each tape replayed in turn,
//!   unattended (the loader up): its `args.txt` put, the runner loaded, the
//!   tape's results (`rp-xash/<tape>.fps`) fetched. No tape named: every
//!   `.rpin` the card's `rp-xash` holds.
//! - `cargo xtask hl-campaign report`: the results added up into
//!   `docs/reports/hl-campaign/<kit>.md`, beside the last kit's.
//! - `cargo xtask hl-campaign bot [first-map]` (K13, the roadmap's 7h10):
//!   the campaign bot plays the whole game on the X51v from the bench
//!   build, in its own game folder (`rp-bench/game`, laid out by `build`
//!   with the routes the PC run played), taped as it plays
//!   (`rp-xash/k13bot.rpin`, R624's recorder) so every kit can replay it.
//!
//! Iterate: Xash's `timedemo` and reviewers' benchmarks time a demo of the
//! server's messages (no AI, physics or scripted scenes) or one stretch of
//! play that can't be run twice, and report one average. Ours replays the
//! owner's real play exactly with the whole game running, on the device, and
//! reports the average, the 1% low and the time under 20 fps worked from
//! every frame (a chapter's 1% low from its frames, never an average of its
//! maps'), and says which campaign maps no tape covers.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The kit's folder.
pub const DIR: &str = "target/hl-campaign";
/// The bench build's own folder on the card (`rp_port_runner::OWN`).
pub const OWN: &str = "rp-bench";
/// The runner's image for the loader.
pub const IMAGE: &str = "rp-port-runner-bench.bin";
/// How long a replay may run before the runner ends it (s): a sitting's
/// tape and its maps' loads.
const LIMIT_SECS: u32 = 3600;

/// The campaign's chapters, each by the maps' names it starts with, in
/// play order (longest prefix wins: `c2a4d` is Questionable Ethics, `c2a4`
/// Residue Processing).
const CHAPTERS: &[(&str, &[&str])] = &[
    ("Black Mesa Inbound", &["c0a0"]),
    ("Anomalous Materials", &["c1a0"]),
    ("Unforeseen Consequences", &["c1a1"]),
    ("Office Complex", &["c1a2"]),
    ("\"We've Got Hostiles\"", &["c1a3"]),
    ("Blast Pit", &["c1a4"]),
    ("Power Up", &["c2a1"]),
    ("On A Rail", &["c2a2"]),
    ("Apprehension", &["c2a3"]),
    ("Residue Processing", &["c2a4", "c2a4a", "c2a4b", "c2a4c"]),
    ("Questionable Ethics", &["c2a4d", "c2a4e", "c2a4f", "c2a4g"]),
    ("Surface Tension", &["c2a5"]),
    ("\"Forget About Freeman!\"", &["c3a1"]),
    ("Lambda Core", &["c3a2"]),
    ("Xen", &["c4a1"]),
    ("Gonarch's Lair", &["c4a2"]),
    (
        "Interloper",
        &["c4a1a", "c4a1b", "c4a1c", "c4a1d", "c4a1e", "c4a1f"],
    ),
    ("Nihilanth", &["c4a3"]),
    ("Endgame", &["c5a1"]),
];

/// The campaign's last map (its last chapter's): the game ends on it, so
/// a route there leaves to no level (the 2026-12-15 bot run went back and
/// forth between it and `c4a3` for six hours, its only changelevel being
/// the landmark back).
#[must_use]
pub fn last_map() -> &'static str {
    CHAPTERS[CHAPTERS.len() - 1].1[0]
}

/// A map's chapter, or `None` for a map outside the campaign.
#[must_use]
pub fn chapter(map: &str) -> Option<&'static str> {
    let mut best: Option<(&'static str, usize)> = None;
    for &(name, prefixes) in CHAPTERS {
        for p in prefixes {
            if map.starts_with(p) && best.is_none_or(|(_, len)| p.len() > len) {
                best = Some((name, p.len()));
            }
        }
    }
    best.map(|(n, _)| n)
}

/// A campaign map: `c` and a digit, `a` and a digit (`c2a5f`).
#[must_use]
pub fn is_campaign(map: &str) -> bool {
    let b = map.as_bytes();
    b.len() >= 4 && b[0] == b'c' && b[1].is_ascii_digit() && b[2] == b'a' && b[3].is_ascii_digit()
}

/// Frames timed: what a result line holds, added up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frames {
    pub frames: u64,
    pub real_ms: u64,
    pub slow_ms: u64,
    /// Frames by whole millisecond.
    pub hist: BTreeMap<u32, u64>,
    /// The fewest frames in one second, at its fewest.
    pub worst: Option<u32>,
    /// Map loads' frames (`rp_port::bench::LOAD_US`), counted apart.
    pub loads: u64,
    pub load_ms: u64,
}

impl Frames {
    pub fn add(&mut self, o: &Frames) {
        self.frames += o.frames;
        self.real_ms += o.real_ms;
        self.slow_ms += o.slow_ms;
        self.loads += o.loads;
        self.load_ms += o.load_ms;
        for (&ms, &k) in &o.hist {
            *self.hist.entry(ms).or_default() += k;
        }
        self.worst = match (self.worst, o.worst) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }

    /// Frames a second (hundredths).
    #[must_use]
    pub fn fps_x100(&self) -> u64 {
        (self.frames * 100_000)
            .checked_div(self.real_ms)
            .unwrap_or(0)
    }

    /// The 1% low (hundredths): the slowest 1% of frames' average rate,
    /// each at its millisecond's middle (as `rp_port::bench::Frames`).
    #[must_use]
    pub fn low1_x100(&self) -> u64 {
        let want = self.frames.div_ceil(100).max(1);
        let (mut n, mut us) = (0u64, 0u64);
        for (&ms, &k) in self.hist.iter().rev() {
            let take = k.min(want - n);
            n += take;
            us += take * (u64::from(ms) * 1000 + 500);
            if n >= want {
                break;
            }
        }
        (n * 100_000_000).checked_div(us).unwrap_or(0)
    }

    /// The share of real time under 20 fps (tenths of a percent).
    #[must_use]
    pub fn slow_permille(&self) -> u64 {
        (self.slow_ms * 1000).checked_div(self.real_ms).unwrap_or(0)
    }
}

/// One result line (`rp-bench: <name> frames=..`): its stretch's name and
/// frames; `None` for any other line or one cut short.
#[must_use]
pub fn parse_line(line: &str) -> Option<(String, Frames)> {
    let rest = line.trim().strip_prefix("rp-bench: ")?;
    let at = rest.find(" frames=")?;
    let name = rest[..at].to_string();
    let mut f = Frames::default();
    let mut seen = 0;
    for kv in rest[at + 1..].split_whitespace() {
        let (k, v) = kv.split_once('=')?;
        match k {
            "frames" => (f.frames, seen) = (v.parse().ok()?, seen | 1),
            "real_ms" => (f.real_ms, seen) = (v.parse().ok()?, seen | 2),
            "slow_ms" => (f.slow_ms, seen) = (v.parse().ok()?, seen | 4),
            "loads" => f.loads = v.parse().ok()?,
            "load_ms" => f.load_ms = v.parse().ok()?,
            "worst" => f.worst = v.split_once('@').and_then(|(n, _)| n.parse().ok()),
            "hist" => {
                for e in v.split(',').filter(|e| !e.is_empty()) {
                    let (ms, k) = e.split_once(':')?;
                    f.hist.insert(ms.parse().ok()?, k.parse().ok()?);
                }
                seen |= 8;
            }
            _ => {}
        }
    }
    // a line with its frames whole: every count, and the frames themselves
    (seen == 15 && f.hist.values().sum::<u64>() == f.frames).then_some((name, f))
}

/// What a tape's results file says: each map's frames in play order, and
/// the whole replay's.
#[derive(Debug, Default)]
pub struct Tape {
    pub maps: Vec<(String, Frames)>,
    pub whole: Option<Frames>,
    /// How near the sitting the replay kept: filler records read past and
    /// filler calls answered without the tape (`None`: not said).
    pub drift: Option<(u64, u64)>,
}

/// A results file's lines read.
#[must_use]
pub fn parse_tape(text: &str) -> Tape {
    let mut t = Tape::default();
    for l in text.lines() {
        let Some(rest) = l.trim().strip_prefix("rp-bench: kept to the tape through ") else {
            continue;
        };
        let nums: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|w| w.parse().ok())
            .collect();
        if let [skipped, filled] = nums[..] {
            t.drift = Some((skipped, filled));
        }
    }
    for (name, f) in text.lines().filter_map(parse_line) {
        if name.starts_with('(') {
            t.whole = Some(f);
        } else {
            t.maps.push((name, f));
        }
    }
    t
}

/// The report for one kit: every tape, map, chapter and the campaign, and
/// the campaign maps no tape covers (`all_maps`: the owner's maps folder).
#[must_use]
pub fn report(kit: &str, tapes: &[(String, Tape)], all_maps: &[String]) -> String {
    let mut by_map: BTreeMap<String, Frames> = BTreeMap::new();
    let mut by_chapter: Vec<(&str, Frames)> = Vec::new();
    let mut campaign = Frames::default();
    let mut outside = Frames::default();
    for (_, t) in tapes {
        for (map, f) in &t.maps {
            by_map.entry(map.clone()).or_default().add(f);
            match chapter(map) {
                Some(c) => {
                    campaign.add(f);
                    match by_chapter.iter_mut().find(|(n, _)| *n == c) {
                        Some((_, cf)) => cf.add(f),
                        None => by_chapter.push((c, f.clone())),
                    }
                }
                None => outside.add(f),
            }
        }
    }
    let order = |c: &str| CHAPTERS.iter().position(|(n, _)| *n == c).unwrap_or(99);
    by_chapter.sort_by_key(|(c, _)| order(c));
    let row = |f: &Frames| {
        format!(
            "{} | {}.{:02} | {}.{:02} | {}.{}% | {} | {}",
            f.frames,
            f.fps_x100() / 100,
            f.fps_x100() % 100,
            f.low1_x100() / 100,
            f.low1_x100() % 100,
            f.slow_permille() / 10,
            f.slow_permille() % 10,
            f.worst.map_or("-".into(), |w| w.to_string()),
            secs(f.real_ms)
        )
    };
    let covered: Vec<&String> = all_maps
        .iter()
        .filter(|m| is_campaign(m) && by_map.contains_key(*m))
        .collect();
    let missing: Vec<&String> = all_maps
        .iter()
        .filter(|m| is_campaign(m) && !by_map.contains_key(*m))
        .collect();
    let total = all_maps.iter().filter(|m| is_campaign(m)).count();
    let mut s = String::new();
    let _ = writeln!(s, "# Half-Life's whole-campaign test, kit {kit}\n");
    let _ = writeln!(
        s,
        "The owner's own play, taped as he played it, replayed on the X51v with the \
         whole game running and every frame timed by the CPU's timer \
         (design/hl-campaign-test.md; `cargo xtask hl-campaign`). The average is all \
         frames over all real time; the 1% low is the slowest 1% of frames' rate, worked \
         from the frames themselves; \"under 20\" is the share of real time spent in frames \
         slower than 20 fps; \"worst s\" is the fewest frames drawn in one second.\n"
    );
    let _ = writeln!(
        s,
        "**Coverage: {} of the {total} campaign maps in the owner's game.** \
         The campaign's numbers are for the covered maps only, not the whole game.\n",
        covered.len()
    );
    let head = "| frames | average fps | 1% low | under 20 | worst s | time |";
    let line = "|---:|---:|---:|---:|---:|---:|";
    let _ = writeln!(s, "## The campaign (covered maps)\n");
    let _ = writeln!(s, "{head}\n{line}\n| {} |\n", row(&campaign));
    let _ = writeln!(
        s,
        "Map loads, not counted above (the frames of 100 ms or more after a map's file \
         opens, until play's first quicker frame): {} frames, {}.\n",
        campaign.loads,
        secs(campaign.load_ms)
    );
    let _ = writeln!(s, "## By chapter\n");
    let _ = writeln!(s, "| chapter {head}\n|---{line}");
    for (c, f) in &by_chapter {
        let _ = writeln!(s, "| {c} | {} |", row(f));
    }
    let _ = writeln!(s, "\n## By map\n");
    let _ = writeln!(s, "| map {head}\n|---{line}");
    let mut maps: Vec<(&String, &Frames)> = by_map.iter().collect();
    maps.sort_by_key(|(m, _)| {
        (
            chapter(m).map_or(99, order),
            all_maps.iter().position(|a| a == *m).unwrap_or(usize::MAX),
        )
    });
    for (m, f) in maps {
        let _ = writeln!(s, "| {m} | {} |", row(f));
    }
    let _ = writeln!(s, "\n## By tape\n");
    let _ = writeln!(
        s,
        "| tape | maps | {}| kept to the tape |\n|---|---{line}---:|",
        &head[2..head.len() - 1]
    );
    for (name, t) in tapes {
        let mut f = Frames::default();
        for (_, m) in &t.maps {
            f.add(m);
        }
        let ended = if t.whole.is_some() {
            ""
        } else {
            " (no end line: cut short)"
        };
        let _ = writeln!(
            s,
            "| {name}{ended} | {} | {} | {} |",
            t.maps
                .iter()
                .map(|(m, _)| m.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            row(&f),
            t.drift.map_or("not said".to_string(), |(sk, fi)| format!(
                "{sk} read past, {fi} filled"
            ))
        );
    }
    if outside.frames > 0 {
        let _ = writeln!(
            s,
            "\nOutside the campaign (menus' maps, the Hazard Course): {} frames, not counted above.",
            outside.frames
        );
    }
    let _ = writeln!(
        s,
        "\n## Not covered yet\n\n{}",
        if missing.is_empty() {
            "None: every campaign map is on a tape.".to_string()
        } else {
            missing
                .iter()
                .map(|m| m.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    s
}

fn secs(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The kit laid out: the runner's image and its card files (`rp-bench`).
///
/// # Errors
/// A file could not be written.
pub fn lay_out(
    root: &Path,
    runner: &Path,
    modules: &[(String, Vec<u8>)],
) -> Result<PathBuf, String> {
    let dir = root.join(DIR);
    let card = dir.join("card");
    let _ = std::fs::remove_dir_all(&card);
    std::fs::create_dir_all(card.join(OWN)).map_err(|e| format!("{}: {e}", dir.display()))?;
    let image = dir.join(IMAGE);
    crate::sdkit::raw_binary(runner, &image)?;
    let elf = dir.join("elf");
    std::fs::create_dir_all(&elf).map_err(|e| format!("{}: {e}", elf.display()))?;
    std::fs::copy(runner, elf.join("rp-port-runner-bench"))
        .map_err(|e| format!("{}: {e}", runner.display()))?;
    let mut list = String::from(
        "The whole-campaign test's bench kit (cargo xtask hl-campaign build).\n\
         Its own files go into rp-bench on the SD card; the game's data, the tapes and\n\
         the results stay in rp-xash. No sram.bin and no lock.bin: Game Mode has\n\
         neither, so the bench runs the game as the owner plays it.\n\n\
         Through the loader's drive mode (cargo xtask drive rw), then each checked:\n\n",
    );
    let mut sums = String::new();
    for (name, bytes) in modules {
        let path = card.join(OWN).join(name);
        if let Some(up) = path.parent() {
            std::fs::create_dir_all(up).map_err(|e| format!("{}: {e}", up.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        let _ = writeln!(
            list,
            "  copy {} to the X51V SD drive as {OWN}/{name}",
            path.display()
        );
        let _ = writeln!(
            sums,
            "  cargo xtask hash {OWN}/{name}   (expect {})",
            String::from_utf8_lossy(&rp_crypto::hex(&rp_crypto::Sha256::digest(bytes)))
        );
    }
    let _ = write!(
        list,
        "{sums}  cargo xtask drive off\n\nThen: cargo xtask hl-campaign run [tape ...], or the bot's whole game: cargo xtask hl-campaign bot [map]\n"
    );
    std::fs::write(dir.join("kit.txt"), &list).map_err(|e| format!("kit.txt: {e}"))?;
    eprint!("{list}");
    Ok(image)
}

/// The words a replay runs with (the bench's `args.txt`): the tape's own
/// command line comes from the tape.
#[must_use]
pub fn args(tape: &str) -> String {
    format!("-rpreplay {tape} -rplimit {LIMIT_SECS}\n")
}

/// The bot's tape on the card (`rp-xash/<name>.rpin`): its whole
/// campaign as R624's recorder keeps any play, for every kit to replay.
pub const BOT_TAPE: &str = "k13bot";
/// The most the X51v's whole bot campaign may take before the runner ends
/// it (s): the PC's whole runs took 2 to 8 hours of play.
pub const BOT_LIMIT_SECS: u32 = 12 * 3600;
/// The bot's own game folder on the card, beside the bench's files: its
/// saves and settings never in the owner's `rp-xash/game`.
pub const BOT_GAME: &str = "game";

/// The words the bot's X51v run starts with (the bench's `args.txt`): the
/// PC run's (`hlbot::args`) less its log file (the runner's card log keeps
/// the bot's lines), with the kit's clock, layout and test volume, the
/// frame rate every five seconds, and the tape.
#[must_use]
pub fn bot_args(first: &str, clock: &str) -> String {
    crate::xashkit::quiet_tests(format!(
        "+map {first} -rpbot -rpend {BOT_LIMIT_SECS} -rplimit {BOT_LIMIT_SECS} -rpnoholdend -rpfps -rpbase /{OWN}/{BOT_GAME} -rodir /Ports -rpclock {clock} -rpdemo {BOT_TAPE} -console +cl_nopred 0 +cl_lw 1 +rp_defaults {} +rp_emit 2",
        crate::xashkit::LAYOUT
    )) + "\n"
}

/// The taped run's words on the X51v (K13, docs/research/hl-taped-run.md):
/// the bot's, from c0a0, with the PC's tapes replayed (`-rptapeplay`) on
/// the tape's own 1/32 s step (`-rpnoload`); `-rpbot` beside them finishes
/// a map whose replay drifts, and the next map's tape takes over. No
/// `-rpdemo`: the tapes are the run's recording, and a demo restarts at
/// every segment's in-game load (the client back, `record` again), its
/// header spooled to the card for ~40 s while the server ran on without
/// the client's moves (the first X51v taped run, 2026-12-22: "the move of
/// frame 3 came at frame 6" on c0a0c and c1a0d, 38 demo parts in 18 maps).
#[must_use]
pub fn taped_args(clock: &str) -> String {
    let bot = bot_args("c0a0", clock);
    let demo = format!(" -rpdemo {BOT_TAPE}");
    format!(
        "{} -rptapeplay {}\n",
        bot.trim_end().replacen(&demo, "", 1),
        crate::hltape::REPEAT
    )
}

/// A map's name as the engine takes one (`c0a0`, `c2a5d`).
#[must_use]
pub fn map_ok(name: &str) -> bool {
    (1..32).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The bot's whole campaign on the X51v from `first` (K13): the routes on
/// the card checked against the PC's, the words put, the bench runner
/// loaded and waited for to the end (the load pulls the card log, where
/// the bot's lines are).
///
/// # Errors
/// No bench kit, a bad map name, the card's routes not the PC's, or a
/// device step failing.
pub fn bot(root: &Path, first: &str, routes: &Path) -> Result<(), String> {
    bot_with(
        root,
        &bot_args(first, &crate::xashkit::clock()),
        first,
        routes,
    )
}

/// The taped run on the X51v (K13): [`taped_args`], the bench kit's
/// routes and tapes checked on the card first (`hl-campaign build` lays
/// the PC's tapes in the bot's game folder).
///
/// # Errors
/// As [`bot`], or no tapes in the bench kit.
pub fn taped(root: &Path, routes: &Path) -> Result<(), String> {
    let tapes = root
        .join(DIR)
        .join("card")
        .join(OWN)
        .join(BOT_GAME)
        .join("valve")
        .join("tapes");
    let mut names: Vec<String> = std::fs::read_dir(&tapes)
        .map_err(|e| {
            format!(
                "{}: {e} (hl-campaign build, after hl-tape record)",
                tapes.display()
            )
        })?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".rpt"))
        .collect();
    names.sort();
    let (Some(first), Some(last)) = (names.first(), names.last()) else {
        return Err(format!("{}: no tapes", tapes.display()));
    };
    eprintln!(
        "==> hl-campaign taped: {} tapes, {first} to {last}",
        names.len()
    );
    for n in [first, last] {
        step(
            root,
            &["hash", &format!("{OWN}/{BOT_GAME}/valve/tapes/{n}")],
            None,
        )?;
    }
    // K13: the run goes on past a leg that ends short of the game's end
    // (out of memory, a crash): the runner loaded again, fresh, from the
    // last segment that began, at the save the X51v made at its start,
    // `+load rpt-NNN -rpfrom N`, as every segment was proven cold on the
    // PC (`hl-tape check`). The first X51v taped runs ran out of memory 17
    // and 19 maps in, 1.8 to 3.5 MiB free in holes too small for the next
    // map's block; a fresh process replays the same moves from the same
    // state, so the play is the tape's either way.
    let clock = crate::xashkit::clock();
    let mut from: Option<u32> = None;
    let mut failed_at: Option<u32> = None;
    for leg in 1..=LEGS {
        let words = leg_args(&taped_args(&clock), from);
        eprintln!(
            "==> hl-campaign taped: leg {leg} from {}",
            from.map_or("c0a0".to_string(), |n| format!("segment {n}"))
        );
        let began = std::time::SystemTime::now();
        let ran = bot_with(root, &words, "c0a0", routes);
        // the leg's own log, never an older leg's (K13's eighth run read
        // the leg before's when this one's wasn't saved, and began its
        // next leg 22 segments on)
        let log = newest_cardlog(root).filter(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= began)
        });
        if log.is_none() {
            return Err(format!(
                "leg {leg}: its card log wasn't saved (cargo xtask cardlog, then the run again from its last segment)"
            ));
        }
        let text = log
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        if text.contains("the game's end reached") {
            eprintln!("==> hl-campaign taped: the game's end reached in leg {leg}");
            return Ok(());
        }
        let Some(n) = last_segment(&text) else {
            return ran.and(Err(format!("leg {leg} began no segment")));
        };
        eprintln!(
            "==> hl-campaign taped: leg {leg} ended in segment {n} ({}): again from its save",
            match &ran {
                Ok(()) => "the program returned",
                Err(e) => e.as_str(),
            }
        );
        if failed_at == Some(n) {
            return Err(format!("segment {n} ended two legs: the run stops"));
        }
        failed_at = Some(n);
        from = Some(n);
    }
    Err(format!("{LEGS} legs without the game's end"))
}

/// The most legs a taped run loads (each a fresh process from a segment).
const LEGS: u32 = 16;

/// A leg's words: the run's from c0a0, or from segment `n`'s save.
#[must_use]
pub fn leg_args(words: &str, from: Option<u32>) -> String {
    match from {
        None => words.to_string(),
        Some(n) => {
            let w = words
                .trim_end()
                .replacen("+map c0a0", &format!("+load rpt-{n:03}"), 1);
            format!("{w} -rpfrom {n}\n")
        }
    }
}

/// The last segment a leg's log says began ("rp-tape: segment N (map) playing").
#[must_use]
pub fn last_segment(log: &str) -> Option<u32> {
    log.lines()
        .filter_map(|l| {
            let at = l.find("rp-tape: segment ")?;
            let rest = &l[at + "rp-tape: segment ".len()..];
            if !rest.trim_end().ends_with(" playing") {
                return None;
            }
            rest.split(' ').next()?.parse().ok()
        })
        .next_back()
}

/// The newest card log `load` saved (local/cardlog).
fn newest_cardlog(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root.join("local").join("cardlog"))
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("port-runner-bench-")
        })
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

fn bot_with(root: &Path, words: &str, first: &str, routes: &Path) -> Result<(), String> {
    let dir = root.join(DIR);
    let image = dir.join(IMAGE);
    if !image.exists() {
        return Err("no bench kit: cargo xtask hl-campaign build first".into());
    }
    if !map_ok(first) {
        return Err(format!("{first}: not a map's name"));
    }
    let laid = dir
        .join("card")
        .join(OWN)
        .join(BOT_GAME)
        .join("valve")
        .join("rpbot.txt");
    let (want, have) = (
        std::fs::read(routes).map_err(|e| format!("{}: {e}", routes.display()))?,
        std::fs::read(&laid).map_err(|e| format!("{}: {e} (hl-campaign build)", laid.display()))?,
    );
    if want != have {
        return Err(format!(
            "the bench kit's routes ({}) are not the PC's ({}): cargo xtask hl-campaign build, then its card copies",
            laid.display(),
            routes.display()
        ));
    }
    eprintln!(
        "==> hl-campaign bot: routes {} (expect it on the card)",
        String::from_utf8_lossy(&rp_crypto::hex(&rp_crypto::Sha256::digest(&want)))
    );
    step(
        root,
        &["hash", &format!("{OWN}/{BOT_GAME}/valve/rpbot.txt")],
        None,
    )?;
    let a = dir.join("args.txt");
    std::fs::write(&a, words).map_err(|e| format!("args.txt: {e}"))?;
    let a = a.display().to_string();
    let img = image.display().to_string();
    step(root, &["put", &a, &format!("{OWN}/args.txt")], None)?;
    step(root, &["load", &img], Some(BOT_LIMIT_SECS + 600))
}

/// A tape's name as the runner takes it (1 to 40 bytes, no folder, no
/// space).
#[must_use]
pub fn tape_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// This xtask again, for one step (each a device command with its own lock
/// and log).
fn step(root: &Path, words: &[&str], wait_secs: Option<u32>) -> Result<(), String> {
    let me = std::env::current_exe().map_err(|e| format!("xtask: {e}"))?;
    let mut c = Command::new(me);
    c.args(words).current_dir(root);
    if let Some(s) = wait_secs {
        c.env("RETROPANE_LOG_WAIT_SECS", s.to_string());
    }
    eprintln!("==> hl-campaign: cargo xtask {}", words.join(" "));
    let st = c
        .status()
        .map_err(|e| format!("xtask {}: {e}", words.join(" ")))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("xtask {} failed ({st})", words.join(" ")))
    }
}

/// Every tape named replayed in turn; each one's results fetched into
/// `target/hl-campaign/results/`. A tape that fails is said and the next
/// goes on.
///
/// # Errors
/// No tape to replay, a bad name, or no kit built.
pub fn run(root: &Path, tapes: &[String]) -> Result<(), String> {
    let dir = root.join(DIR);
    let image = dir.join(IMAGE);
    if !image.exists() {
        return Err("no bench kit: cargo xtask hl-campaign build first".into());
    }
    if tapes.is_empty() {
        return Err(
            "usage: cargo xtask hl-campaign run <tape> [tape ...] (rp-xash/<tape>.rpin)".into(),
        );
    }
    let results = dir.join("results");
    std::fs::create_dir_all(&results).map_err(|e| format!("{}: {e}", results.display()))?;
    let mut failed = Vec::new();
    for t in tapes {
        if !tape_ok(t) {
            return Err(format!("{t}: not a tape's name"));
        }
        let a = dir.join("args.txt");
        std::fs::write(&a, args(t)).map_err(|e| format!("args.txt: {e}"))?;
        let a = a.display().to_string();
        let img = image.display().to_string();
        let out_path = results.join(format!("{t}.fps"));
        // this run's numbers, never the last run's: `get` refuses to write
        // over a file, and a stale one would be reported as this run's
        // (2026-12-12: every fetch refused, the old files left in place)
        if out_path.exists() {
            std::fs::remove_file(&out_path)
                .map_err(|e| format!("{}: the last run's results: {e}", out_path.display()))?;
        }
        let out = out_path.display().to_string();
        let card_fps = format!("rp-xash/{t}.fps");
        let r = step(root, &["put", &a, &format!("{OWN}/args.txt")], None)
            .and_then(|()| step(root, &["load", &img], Some(LIMIT_SECS + 600)))
            .and_then(|()| step(root, &["get", &card_fps, &out], None));
        match r {
            Ok(()) => eprintln!("==> hl-campaign: {t} replayed, results in {out}"),
            Err(e) => {
                eprintln!("==> hl-campaign: {t}: {e}");
                failed.push(t.clone());
            }
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("not replayed: {}", failed.join(", ")))
    }
}

/// The report from every results file, into `docs/reports/hl-campaign/<kit>.md`.
///
/// # Errors
/// No results, or the report could not be written.
pub fn write_report(root: &Path, kit: &str, valve: &Path) -> Result<PathBuf, String> {
    let results = root.join(DIR).join("results");
    let mut tapes = Vec::new();
    let mut names: Vec<PathBuf> = std::fs::read_dir(&results)
        .map_err(|e| format!("{}: {e}", results.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "fps"))
        .collect();
    names.sort();
    for p in names {
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let name = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        tapes.push((name, parse_tape(&text)));
    }
    if tapes.is_empty() {
        return Err("no results: cargo xtask hl-campaign run first".into());
    }
    let maps_dir = valve.join("maps");
    let mut all: Vec<String> = std::fs::read_dir(&maps_dir)
        .map_err(|e| format!("{}: {e}", maps_dir.display()))?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.strip_suffix(".bsp").map(str::to_string)
        })
        .filter(|m| is_campaign(m))
        .collect();
    all.sort();
    let text = report(kit, &tapes, &all);
    let out = root.join("docs").join("reports").join("hl-campaign");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let path = out.join(format!("{kit}.md"));
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!("==> hl-campaign: the report: {}", path.display());
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(frames: u64, real_ms: u64, slow_ms: u64, hist: &[(u32, u64)]) -> Frames {
        Frames {
            frames,
            real_ms,
            slow_ms,
            hist: hist.iter().copied().collect(),
            worst: Some(10),
            loads: 0,
            load_ms: 0,
        }
    }

    #[test]
    fn the_chapters_take_the_longest_prefix() {
        assert_eq!(chapter("c0a0e"), Some("Black Mesa Inbound"));
        assert_eq!(chapter("c2a4"), Some("Residue Processing"));
        assert_eq!(chapter("c2a4c"), Some("Residue Processing"));
        assert_eq!(chapter("c2a4d"), Some("Questionable Ethics"));
        assert_eq!(chapter("c4a1"), Some("Xen"));
        assert_eq!(chapter("c4a1c"), Some("Interloper"));
        assert_eq!(chapter("c4a2b"), Some("Gonarch's Lair"));
        assert_eq!(chapter("t0a0"), None);
        assert!(is_campaign("c2a5f") && !is_campaign("t0a0") && !is_campaign("crossfire"));
    }

    /// The line the device writes (`rp_port::bench::line`) read back exactly;
    /// a line cut short is refused, never half counted.
    #[test]
    fn a_result_line_reads_back_and_a_cut_one_is_refused() {
        let l = "rp-bench: c1a0e frames=100 real_ms=2040 slow_ms=60 fps=49.01 low1=16.52 slow=2.9% worst=46@1s hist=20:99,60:1";
        let (name, got) = parse_line(l).unwrap();
        assert_eq!(name, "c1a0e");
        assert_eq!(
            got,
            Frames {
                worst: Some(46),
                ..f(100, 2040, 60, &[(20, 99), (60, 1)])
            }
        );
        assert_eq!(
            (got.fps_x100(), got.low1_x100(), got.slow_permille()),
            (4901, 1652, 29)
        );
        let whole = "rp-bench: (the whole replay) frames=1 real_ms=5 slow_ms=0 fps=200.00 low1=181.81 slow=0.0% hist=5:1";
        assert_eq!(parse_line(whole).unwrap().0, "(the whole replay)");
        assert!(parse_line(&l[..l.len() - 5]).is_none(), "cut in its frames");
        let with_loads = "rp-bench: c0a0 frames=1 real_ms=5 slow_ms=0 loads=3 load_ms=9100 fps=200.00 low1=181.81 slow=0.0% hist=5:1";
        let got = parse_line(with_loads).unwrap().1;
        assert_eq!((got.loads, got.load_ms), (3, 9100));
        assert!(parse_line("rp-bench: c1a0e frames=3 real_ms=1").is_none());
        assert!(parse_line("runner: something else").is_none());
    }

    /// A chapter's 1% low comes from its frames, not its maps' lows: one
    /// slow map among fast ones.
    #[test]
    fn a_chapters_numbers_come_from_its_frames() {
        let fast = f(990, 9900, 0, &[(10, 990)]);
        let slow = f(10, 1000, 1000, &[(100, 10)]);
        let mut t = Tape::default();
        t.maps.push(("c1a1".into(), fast.clone()));
        t.maps.push(("c1a1a".into(), slow.clone()));
        t.whole = Some(Frames::default());
        let all: Vec<String> = ["c1a1", "c1a1a", "c1a1b", "t0a0"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let r = report("abc1234", &[("rec-1".into(), t)], &all);
        // 1000 frames in 10.9 s: 91.74 fps; the slowest 1% (10 frames) at
        // 100.5 ms: 9.95; a ninth of the time under 20 fps
        assert!(
            r.contains("| Unforeseen Consequences | 1000 | 91.74 | 9.95 | 9.1% | 10 | 0:10 |"),
            "{r}"
        );
        assert!(r.contains("**Coverage: 2 of the 3 campaign maps"), "{r}");
        assert!(r.contains("## Not covered yet\n\nc1a1b"), "{r}");
    }

    #[test]
    fn a_replays_words_and_its_tapes_names() {
        assert_eq!(
            args("rec-20261211-225851"),
            "-rpreplay rec-20261211-225851 -rplimit 3600\n"
        );
        assert!(tape_ok("rec-20261211-225851"));
        assert!(!tape_ok("../x") && !tape_ok("a b") && !tape_ok("") && !tape_ok(&"a".repeat(41)));
    }

    #[test]
    fn the_bots_x51v_words_keep_its_own_folder_tape_and_quiet() {
        let a = bot_args("c0a0", "1 2 3 4");
        assert!(a.starts_with("+map c0a0 -rpbot "), "{a}");
        // its own game folder, never the owner's rp-xash/game
        assert!(a.contains(" -rpbase /rp-bench/game "), "{a}");
        assert!(a.contains(" -rpdemo k13bot "), "{a}");
        assert!(a.contains(" -rpclock 1 2 3 4 "), "{a}");
        assert!(a.contains(" +volume 0.05"), "{a}");
        // the card log keeps the bot's lines: no engine.log written a line at a time
        assert!(!a.contains(" -log"), "{a}");
        assert!(
            a.ends_with('\n') && a.split_whitespace().count() <= 64,
            "{a}"
        );
        assert!(tape_ok(BOT_TAPE));
        assert!(map_ok("c2a5d") && !map_ok("c0a0;quit") && !map_ok(""));
    }

    /// The taped run's words: the bot's from c0a0 with the tapes replayed
    /// on their own step, the bot beside them for a drifted map, within the
    /// runner's line.
    #[test]
    fn the_taped_runs_words_replay_with_the_bot_beside() {
        let a = taped_args("1 2 3 4");
        assert!(a.starts_with("+map c0a0 -rpbot "), "{a}");
        assert!(
            a.ends_with(" -rptapeplay -rpnoload -rpsearchwork 60\n"),
            "{a}"
        );
        assert!(!a.contains("-rpdemo"), "{a}");
        let b = leg_args(&a, Some(19));
        assert!(b.starts_with("+load rpt-019 -rpbot "), "{b}");
        assert!(b.ends_with(" -rpfrom 19\n"), "{b}");
        crate::xashkit::args_fit(b.trim_end()).unwrap();
        assert_eq!(leg_args(&a, None), a);
        let log = "[00:01] rp-tape: segment 3 (c0a0c) playing\nrp-tape: segment 3 begins\n[00:02] rp-tape: segment 12 (c1a1) playing\n";
        assert_eq!(last_segment(log), Some(12));
        assert_eq!(last_segment("nothing"), None);
        assert!(a.split_whitespace().count() <= 64, "{a}");
        crate::xashkit::args_fit(a.trim_end()).unwrap();
    }
}
