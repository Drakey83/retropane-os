//! `cargo xtask xash-profile <samples.bin> [elf folder]`: where a run of the
//! port runner spent its time, from the program-counter samples it wrote
//! with `-rpsample` (`rt::start_sampling`, R285).
//!
//! Each sample is the interrupted instruction and the return address of
//! the function it was in. Both are named against the ELFs that ran (the
//! runner's and each module's, linked at the addresses they run at,
//! ADR-0039 rule 2), and counted by the run's steps: the engine's start
//! (step 2 to 3), the map's start (3 to 4), the play (4 to 5) and the
//! end. A leaf function's samples (the software-float helpers, `memcpy`)
//! are also counted by their callers, which a flat count of where the
//! program was cannot say.
//!
//! Iterate, don't imitate (rule 0). The textbook profiler instruments the
//! program (`gprof`'s `-pg`: a call into the profiler at every function's
//! start, which on this CPU would swamp the small float helpers it should
//! measure); Windows CE's Monte Carlo profiler and Linux's `perf` sample
//! from a timer or a counter's interrupt inside the OS and keep a kernel
//! buffer. Ours samples the unchanged program on the X51v itself (the
//! emulator's CPU is not the device's), keeps the samples in the runner's
//! own RAM, names them on the PC against the very files that ran, and
//! adds each sample's caller, so a float helper's time is charged to the
//! code that asked for it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use crate::symbols::{Symbol, code_symbols, function_at, llvm_tool};

/// The samples' file, as the runner writes it (`SAMPLE_FILE`).
#[derive(Debug, PartialEq, Eq)]
pub struct Samples {
    pub hz: u32,
    /// Ticks that found the room full (samples lost at the end).
    pub full: u32,
    /// The sample at each of the run's steps 1 to 5 (`u32::MAX`: not reached).
    pub at: [u32; 5],
    /// Each sample: where, and the return address.
    pub pairs: Vec<(u32, u32)>,
    /// R346 (RPSAMP2): one sample in `keep` kept of a frame not slow (0:
    /// every sample), every sample of a frame of `slow_us` or more, behind
    /// a mark ([`SLOW_MARK`]).
    pub keep: u32,
    pub slow_us: u32,
    /// R1044 (`RPFRAME1` after the samples): each frame's end, as (the
    /// samples taken when it ended, its microseconds).
    pub frames: Vec<(u32, u32)>,
}

const MAGIC: &[u8; 8] = b"RPSAMP1\0";
const MAGIC2: &[u8; 8] = b"RPSAMP2\0";
const HEAD: usize = 8 + 4 * 8;
const HEAD2: usize = 8 + 4 * 10;
/// A slow frame's mark (`rt::SAMPLE_SLOW_MARK`): its second word the
/// frame's samples (low 16 bits) and milliseconds (high 16).
const SLOW_MARK: u32 = 0xFFFF_FFFF;
/// R1044: the frames' table after the samples (`gfx::SampleFrames`).
const FRAMES_MAGIC: &[u8; 8] = b"RPFRAME1";
/// The owner's floor: a frame over this is under 30 fps (2026-12-22).
const FLOOR_US: u32 = 33_333;

/// The file's samples, or why it is not one.
pub fn parse(bytes: &[u8]) -> Result<Samples, String> {
    let two = bytes.len() >= HEAD2 && &bytes[..8] == MAGIC2;
    if !two && (bytes.len() < HEAD || &bytes[..8] != MAGIC) {
        return Err("not a samples file (no RPSAMP1 or RPSAMP2 header)".into());
    }
    let word = |k: usize| u32::from_le_bytes(bytes[8 + 4 * k..12 + 4 * k].try_into().unwrap());
    let (hz, taken, full) = (word(0), word(1) as usize, word(2));
    let at = [word(3), word(4), word(5), word(6), word(7)];
    let (keep, slow_us) = if two { (word(8), word(9)) } else { (0, 0) };
    let body = &bytes[if two { HEAD2 } else { HEAD }..];
    let (body, frames) = match body.get(taken * 8..) {
        Some(tail) if tail.len() >= 16 && &tail[..8] == FRAMES_MAGIC => {
            let k = u32::from_le_bytes(tail[8..12].try_into().unwrap()) as usize;
            let table = &tail[16..];
            if table.len() != k * 8 {
                return Err(format!(
                    "the frames' table says {k} frames, the file holds {} bytes of them",
                    table.len()
                ));
            }
            let frames = table
                .as_chunks::<8>()
                .0
                .iter()
                .map(|c| {
                    (
                        u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                        u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
                    )
                })
                .collect();
            (&body[..taken * 8], frames)
        }
        _ => (body, Vec::new()),
    };
    if body.len() != taken * 8 {
        return Err(format!(
            "the header says {taken} samples, the file holds {} bytes of them",
            body.len()
        ));
    }
    let pairs = body
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| {
            (
                u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
            )
        })
        .collect();
    Ok(Samples {
        hz,
        full,
        at,
        pairs,
        keep,
        slow_us,
        frames,
    })
}

/// The code of the files that ran: each one's name and its functions.
pub struct Code(Vec<(String, Vec<Symbol>)>);

impl Code {
    /// The functions of each ELF (`name`, path), from `llvm-nm`.
    pub fn load(elfs: &[(&str, &Path)]) -> Result<Self, String> {
        let mut out = Vec::new();
        for (name, elf) in elfs {
            if !elf.is_file() {
                return Err(format!("{}: no such ELF", elf.display()));
            }
            let nm = Command::new(llvm_tool("llvm-nm"))
                .args(["-n", "-S", "-C", "--defined-only"])
                .arg(elf)
                .output()
                .map_err(|e| format!("llvm-nm: {e}"))?;
            if !nm.status.success() {
                return Err(format!("llvm-nm: {}", String::from_utf8_lossy(&nm.stderr)));
            }
            out.push((
                (*name).to_string(),
                code_symbols(&String::from_utf8_lossy(&nm.stdout)),
            ));
        }
        Ok(Self(out))
    }

    /// From symbol lists already made (tests).
    #[cfg(test)]
    fn of(parts: Vec<(&str, Vec<Symbol>)>) -> Self {
        Self(parts.into_iter().map(|(n, s)| (n.to_string(), s)).collect())
    }

    /// `module: function` for an address, or where it is not code.
    fn name(&self, addr: u32) -> String {
        for (module, symbols) in &self.0 {
            if let Some((f, _)) = function_at(symbols, addr) {
                return format!("{module}: {f}");
            }
        }
        format!("(no function at {addr:#010x})")
    }

    /// The module an address is in.
    fn module(&self, addr: u32) -> &str {
        self.0
            .iter()
            .find(|(_, s)| function_at(s, addr).is_some())
            .map_or("(elsewhere)", |(m, _)| m.as_str())
    }
}

/// A leaf helper whose time is better told by its callers: the
/// software-float and integer-division helpers and the memory copies.
fn helper(function: &str) -> bool {
    // The module's name off, and a path's (`compiler_builtins::float::add::__addsf3`).
    let f = function.rsplit(": ").next().unwrap_or(function);
    let f = f.rsplit("::").next().unwrap_or(f);
    // Ours (`rp_fadd_asm`, `rp_fmul_rs`; `rp_hal_mem::float::mul_special`).
    if function.contains("rp_hal_mem::float::")
        || (f.starts_with("rp_f") && (f.ends_with("_asm") || f.ends_with("_rs")))
    {
        return true;
    }
    f.starts_with("__aeabi_")
        || f.starts_with("__") && ["sf", "df", "si", "di"].iter().any(|t| f.contains(t))
        || ["memcpy", "memset", "memmove", "memcmp", "strlen", "strcmp"].contains(&f)
}

/// The report: each stretch of the run, its time, its modules' shares, the
/// functions most sampled, and the callers of the helpers among them; for
/// an RPSAMP2 file kept by the frame (R346), each stretch's whole-run
/// picture (one in N) and, apart, its slow frames' (every sample).
#[must_use]
pub fn report(s: &Samples, code: &Code, top: usize) -> String {
    let n = s.pairs.len() as u32;
    let each_us = 1_000_000 / u64::from(s.hz.max(1));
    let ms = |k: u64| k * each_us / 1000;
    // each sample: 0 the run's one-in-N (or every sample), 1 a slow
    // frame's (the k-th of its frame), 2 a mark
    let mut kind = vec![(0u8, 0u32); s.pairs.len()];
    let mut slow_frames = Vec::new();
    let mut i = 0;
    while i < s.pairs.len() {
        if s.keep > 0 && s.pairs[i].0 == SLOW_MARK {
            let k = (s.pairs[i].1 & 0xFFFF) as usize;
            kind[i] = (2, 0);
            slow_frames.push((i, s.pairs[i].1 >> 16));
            for j in 0..k.min(s.pairs.len() - i - 1) {
                kind[i + 1 + j] = (1, j as u32);
            }
            i += 1 + k;
        } else {
            i += 1;
        }
    }
    let at = |i: usize| s.at[i].min(n);
    let stretches = [
        ("the engine's start (step 2 to 3)", 0, at(2)),
        ("the map's start (step 3 to 4)", at(2), at(3)),
        ("the play (step 4 to 5)", at(3), at(4)),
        ("the end (step 5 on)", at(4), n),
    ];
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{n} samples at {} a second{}{}",
        s.hz,
        if s.keep > 0 {
            format!(
                ", one in {} kept but every sample of a frame of {} ms or more ({} such frames)",
                s.keep,
                s.slow_us / 1000,
                slow_frames.len()
            )
        } else {
            format!(" ({} ms)", ms(u64::from(n)))
        },
        if s.full > 0 {
            format!(
                "; {} more found the room full: the run's last {} ms not sampled",
                s.full,
                ms(u64::from(s.full))
            )
        } else {
            String::new()
        }
    );
    let keep = u64::from(s.keep.max(1));
    for (what, from, to) in stretches {
        let (from, to) = (from as usize, to.max(from) as usize);
        if from >= to {
            continue;
        }
        // the run's picture: one in N, a slow frame's samples thinned the same way
        let run: Vec<(u32, u32)> = (from..to)
            .filter(|&k| match kind[k] {
                (0, _) => true,
                (1, j) => u64::from(j) % keep == 0,
                _ => false,
            })
            .map(|k| s.pairs[k])
            .collect();
        let slow: Vec<(u32, u32)> = (from..to)
            .filter(|&k| kind[k].0 == 1)
            .map(|k| s.pairs[k])
            .collect();
        if run.is_empty() && slow.is_empty() {
            continue;
        }
        let _ = writeln!(
            out,
            "\n== {what}: {} samples, {} ms",
            run.len(),
            ms(run.len() as u64 * keep)
        );
        profile(&mut out, &run, code, top);
        if !slow.is_empty() {
            let frames: Vec<u32> = slow_frames
                .iter()
                .filter(|(k, _)| (from..to).contains(k))
                .map(|f| f.1)
                .collect();
            let total: u32 = frames.iter().sum();
            let _ = writeln!(
                out,
                "\n== {what}, its slow frames only (R346): {} frames of {} ms or more, {} ms on average, {} samples (every one)",
                frames.len(),
                s.slow_us / 1000,
                total / (frames.len() as u32).max(1),
                slow.len()
            );
            profile(&mut out, &slow, code, top);
            // RETROPANE_PROFILE_FRAMES=N: the stretch's N slowest frames,
            // each by itself in the order they came (the owner, run 316:
            // "a hitch i had during the initial fire fight": the slow
            // frames' sum says what slow frames cost, not what one was)
            let each: usize = std::env::var("RETROPANE_PROFILE_FRAMES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut worst: Vec<(usize, u32)> = slow_frames
                .iter()
                .filter(|(k, _)| (from..to).contains(k))
                .copied()
                .collect();
            worst.sort_by_key(|f| core::cmp::Reverse(f.1));
            worst.truncate(each);
            worst.sort_by_key(|f| f.0);
            for (k, took) in worst {
                let one: Vec<(u32, u32)> = (k + 1..s.pairs.len())
                    .take_while(|&j| kind[j].0 == 1)
                    .map(|j| s.pairs[j])
                    .collect();
                // (the run's samples are one in `keep`, a slow frame's all)
                let before = (from..k)
                    .map(|j| match kind[j].0 {
                        0 => keep,
                        1 => 1,
                        _ => 0,
                    })
                    .sum::<u64>();
                let _ = writeln!(
                    out,
                    "
== one slow frame of {what}: {took} ms, about {} ms of samples into the stretch, {} samples",
                    ms(before),
                    one.len()
                );
                profile(&mut out, &one, code, top.min(40));
            }
        }
    }
    if !s.frames.is_empty() {
        by_frame(&mut out, s, code, at(3), at(4), top);
    }
    out
}

/// R1044: the play's frames, each with its own samples (the samples taken
/// between its start and its end): the frames over the floor against the
/// rest, each function's milliseconds a frame in both, sorted by what the
/// slow frames spend more; then the slowest frames one by one.
fn by_frame(out: &mut String, s: &Samples, code: &Code, from: u32, to: u32, top: usize) {
    let each_us = 1_000_000 / u64::from(s.hz.max(1));
    // each frame's samples: [the last frame's end, its end), in the play
    let mut frames = Vec::new();
    let mut start = 0u32;
    for (i, &(end, us)) in s.frames.iter().enumerate() {
        let end = end.min(s.pairs.len() as u32);
        // the first frame's time is no frame's (the game's start)
        if i > 0 && start >= from && end <= to && end > start {
            frames.push((start as usize, end as usize, us));
        }
        start = end;
    }
    if frames.is_empty() {
        return;
    }
    let (slow, fast): (Vec<_>, Vec<_>) = frames.iter().partition(|f| f.2 > FLOOR_US);
    let mean = |fs: &[&(usize, usize, u32)]| {
        fs.iter().map(|f| u64::from(f.2)).sum::<u64>() / (fs.len() as u64).max(1)
    };
    let worst = frames.iter().map(|f| f.2).max().unwrap_or(0);
    let _ = writeln!(
        out,
        "\n== the play by frame (R1044): {} frames, {} over {:.1} ms ({:.0}%), the slowest {:.1} ms; a slow frame {:.1} ms on average, the others {:.1} ms",
        frames.len(),
        slow.len(),
        f64::from(FLOOR_US) / 1000.0,
        100.0 * slow.len() as f64 / frames.len() as f64,
        f64::from(worst) / 1000.0,
        mean(&slow) as f64 / 1000.0,
        mean(&fast) as f64 / 1000.0
    );
    // each function's samples in each group
    let count = |fs: &[&(usize, usize, u32)]| {
        let mut m: HashMap<String, u64> = HashMap::new();
        for f in fs {
            for &(pc, _) in &s.pairs[f.0..f.1] {
                *m.entry(code.name(pc)).or_default() += 1;
            }
        }
        m
    };
    let (cs, cf) = (count(&slow), count(&fast));
    // the sampler's real rate, from the frames themselves (Game Mode's
    // kernel sampler ran ~1,750 a second when asked for 1,000, run
    // today-0250): each function's share of the frames' own time
    let sampled: usize = frames.iter().map(|f| f.1 - f.0).sum();
    let timed: u64 = frames.iter().map(|f| u64::from(f.2)).sum();
    let each_us = if sampled > 0 {
        timed as f64 / sampled as f64
    } else {
        each_us as f64
    };
    let _ = writeln!(
        out,
        "the sampler's rate in these frames: {:.0} a second",
        1e6 / each_us
    );
    let per = |k: u64, n: usize| k as f64 * each_us / 1000.0 / (n.max(1) as f64);
    let mut names: Vec<&String> = cs.keys().chain(cf.keys()).collect();
    names.sort();
    names.dedup();
    let mut rows: Vec<(f64, f64, &String)> = names
        .into_iter()
        .map(|n| {
            (
                per(cs.get(n).copied().unwrap_or(0), slow.len()),
                per(cf.get(n).copied().unwrap_or(0), fast.len()),
                n,
            )
        })
        .collect();
    rows.sort_by(|a, b| (b.0 - b.1).total_cmp(&(a.0 - a.1)).then(a.2.cmp(b.2)));
    let (ss, sf): (f64, f64) = (
        rows.iter().map(|r| r.0).sum(),
        rows.iter().map(|r| r.1).sum(),
    );
    let _ = writeln!(
        out,
        "sampled ms a frame: {ss:.1} in a slow frame, {sf:.1} in the others; what the slow frames spend more, ms a frame (slow, others, more):"
    );
    for (a, b, n) in rows.iter().take(top) {
        let _ = writeln!(out, "  {a:6.2} {b:6.2} {:+6.2}  {n}", a - b);
    }
    // RETROPANE_PROFILE_FRAMES=N: the N slowest frames, each by itself
    let each: usize = std::env::var("RETROPANE_PROFILE_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let mut worst: Vec<&(usize, usize, u32)> = frames.iter().collect();
    worst.sort_by_key(|f| core::cmp::Reverse(f.2));
    worst.truncate(each);
    worst.sort_by_key(|f| f.0);
    for f in worst {
        let _ = writeln!(
            out,
            "\n== one frame of the play: {:.1} ms, {} samples, from sample {}",
            f64::from(f.2) / 1000.0,
            f.1 - f.0,
            f.0
        );
        profile(out, &s.pairs[f.0..f.1], code, top.min(12));
    }
}

/// One part's modules, helpers' share and functions most sampled.
fn profile(out: &mut String, part: &[(u32, u32)], code: &Code, top: usize) {
    let total = part.len().max(1) as f64;
    let pct = |k: usize| 100.0 * k as f64 / total;
    let mut modules: HashMap<&str, usize> = HashMap::new();
    let mut functions: HashMap<String, usize> = HashMap::new();
    let mut callers: HashMap<String, HashMap<String, usize>> = HashMap::new();
    // `RETROPANE_PROFILE_CALLERS`: more functions whose callers are shown
    // (comma-separated parts of their names, as `rp_time_us,rp_snd_write`).
    let asked = std::env::var("RETROPANE_PROFILE_CALLERS").unwrap_or_default();
    let asked: Vec<&str> = asked.split(',').filter(|a| !a.is_empty()).collect();
    for &(pc, lr) in part {
        *modules.entry(code.module(pc)).or_default() += 1;
        let f = code.name(pc);
        if helper(&f) || asked.iter().any(|a| f.contains(a)) {
            *callers
                .entry(f.clone())
                .or_default()
                .entry(code.name(lr))
                .or_default() += 1;
        }
        *functions.entry(f).or_default() += 1;
    }
    let mut modules: Vec<_> = modules.into_iter().collect();
    modules.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let _ = write!(out, "by module:");
    for (m, k) in &modules {
        let _ = write!(out, " {m} {:.1}%", pct(*k));
    }
    let _ = writeln!(out);
    let helpers: usize = functions
        .iter()
        .filter(|(f, _)| helper(f))
        .map(|(_, k)| k)
        .sum();
    let _ = writeln!(
        out,
        "in the helpers (software float, division, memory copies): {:.1}%",
        pct(helpers)
    );
    let mut functions: Vec<_> = functions.into_iter().collect();
    functions.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (f, k) in functions.iter().take(top) {
        let _ = writeln!(out, "  {:5.1}%  {k:6}  {f}", pct(*k));
        if let Some(by) = callers.get(f) {
            let mut by: Vec<_> = by.iter().collect();
            by.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            // `RETROPANE_PROFILE_CALLERS_N`: how many callers a function (3).
            let most = std::env::var("RETROPANE_PROFILE_CALLERS_N")
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(3);
            for (c, j) in by.iter().take(most) {
                let _ = writeln!(
                    out,
                    "           {:5.1}% of it from {c}",
                    100.0 * **j as f64 / *k as f64
                );
            }
        }
    }
}

/// `cargo xtask xash-profile`: the report for `file`, named against the
/// modules' ELFs in `modules` (`engine.elf`, `client.elf`, `server.elf`)
/// and the runner's ELF `runner`: the kit keeps the ones it sent in its
/// `elf` folder.
pub fn run(file: &Path, modules: &Path, runner: &Path) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let samples = parse(&bytes)?;
    let runner = runner.to_path_buf();
    let (engine, client, server) = (
        modules.join("engine.elf"),
        modules.join("client.elf"),
        modules.join("server.elf"),
    );
    let code = Code::load(&[
        ("engine", &engine),
        ("client", &client),
        ("server", &server),
        ("runner", &runner),
    ])?;
    // RETROPANE_PROFILE_TOP: a longer list (a flat profile's tail, R324)
    let top = std::env::var("RETROPANE_PROFILE_TOP")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| (1..=1000).contains(&n))
        .unwrap_or(25);
    Ok(report(&samples, &code, top))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(hz: u32, full: u32, at: [u32; 5], pairs: &[(u32, u32)]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        for w in [hz, pairs.len() as u32, full].iter().chain(at.iter()) {
            b.extend_from_slice(&w.to_le_bytes());
        }
        for (p, l) in pairs {
            b.extend_from_slice(&p.to_le_bytes());
            b.extend_from_slice(&l.to_le_bytes());
        }
        b
    }

    fn sym(start: u32, size: u32, name: &str) -> Symbol {
        Symbol {
            start,
            size,
            name: name.into(),
        }
    }

    #[test]
    fn a_samples_file_reads_back_and_a_damaged_one_is_refused() {
        let pairs = [(0x10, 0x20), (0x30, 0x40)];
        let at = [0, 0, 1, u32::MAX, u32::MAX];
        let b = file(1000, 3, at, &pairs);
        assert_eq!(
            parse(&b).unwrap(),
            Samples {
                hz: 1000,
                full: 3,
                at,
                pairs: pairs.to_vec(),
                keep: 0,
                slow_us: 0,
                frames: Vec::new(),
            }
        );
        assert!(parse(&b[..b.len() - 1]).is_err(), "a sample cut short");
        assert!(parse(b"RPSAMP2\0").is_err(), "a header cut short");
        assert!(parse(b"RPSAMP3\0").is_err());
        let mut wrong = b.clone();
        wrong[0] = b'X';
        assert!(parse(&wrong).is_err());
    }

    #[test]
    fn the_play_is_split_by_frame_and_the_slow_frames_extra_is_named() {
        let code = Code::of(vec![(
            "engine",
            vec![
                sym(0x1000, 0x100, "SV_Physics"),
                sym(0x2000, 0x100, "R_Draw"),
            ],
        )]);
        // the play from sample 1: a first frame (no frame's time), then a
        // fast frame of 2 draws and a slow one of 2 draws and 3 physics
        let pairs = [
            (0x2000, 0),
            (0x2004, 0),
            (0x2004, 0),
            (0x2004, 0),
            (0x2004, 0),
            (0x1004, 0),
            (0x1004, 0),
            (0x1004, 0),
        ];
        let mut b = file(1000, 0, [0, 0, 0, 1, 8], &pairs);
        let frames = [(1u32, 9_000u32), (3, 30_000), (8, 40_000)];
        b.extend_from_slice(FRAMES_MAGIC);
        b.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        for (t, us) in frames {
            b.extend_from_slice(&t.to_le_bytes());
            b.extend_from_slice(&us.to_le_bytes());
        }
        let s = parse(&b).unwrap();
        assert_eq!(s.frames, frames.to_vec());
        let r = report(&s, &code, 10);
        assert!(
            r.contains("2 frames, 1 over 33.3 ms (50%), the slowest 40.0 ms"),
            "{r}"
        );
        // 7 samples in 70 ms of frames: one each 10 ms
        assert!(
            r.contains("the sampler's rate in these frames: 100 a second"),
            "{r}"
        );
        assert!(r.contains("30.00   0.00 +30.00  engine: SV_Physics"), "{r}");
        assert!(r.contains("20.00  20.00  +0.00  engine: R_Draw"), "{r}");
        let mut short = b.clone();
        short.pop();
        assert!(parse(&short).is_err(), "a frames' table cut short");
    }

    #[test]
    fn samples_are_named_split_by_step_and_a_helper_is_charged_to_its_callers() {
        let code = Code::of(vec![
            (
                "engine",
                vec![
                    sym(0x1000, 0x100, "R_BuildLightMap"),
                    sym(0x1100, 0x40, "__aeabi_fmul"),
                    sym(0x1200, 0x80, "Mod_LoadFaces"),
                ],
            ),
            ("runner", vec![sym(0x9000, 0x40, "memcpy")]),
        ]);
        // The engine's start: 2 samples; the map's: 6; the play: 2.
        let pairs = [
            (0x1210, 0),
            (0x9004, 0x1220),
            (0x1110, 0x1010),
            (0x1110, 0x1010),
            (0x1110, 0x1210),
            (0x1004, 0),
            (0x1004, 0),
            (0x5000, 0),
            (0x1004, 0),
            (0x1004, 0),
        ];
        let at = [0, 0, 2, 8, 10];
        let r = report(&parse(&file(1000, 0, at, &pairs)).unwrap(), &code, 10);
        let map = r
            .split("== the map's start")
            .nth(1)
            .unwrap()
            .split("== the play")
            .next()
            .unwrap();
        assert!(map.contains("6 samples, 6 ms"), "{map}");
        assert!(map.contains("50.0%       3  engine: __aeabi_fmul"), "{map}");
        assert!(
            map.contains("66.7% of it from engine: R_BuildLightMap"),
            "{map}"
        );
        assert!(
            map.contains("33.3% of it from engine: Mod_LoadFaces"),
            "{map}"
        );
        assert!(map.contains("(no function at 0x00005000)"), "{map}");
        assert!(
            map.contains("in the helpers (software float, division, memory copies): 50.0%"),
            "{map}"
        );
        assert!(
            map.contains("by module: engine 83.3% (elsewhere) 16.7%"),
            "{map}"
        );
        let start = r
            .split("== the engine's start")
            .nth(1)
            .unwrap()
            .split("== the map")
            .next()
            .unwrap();
        assert!(
            start.contains("runner: memcpy") && start.contains("of it from engine: Mod_LoadFaces"),
            "{start}"
        );
        assert!(
            !r.contains("== the end"),
            "no samples after step 5: no stretch"
        );
    }

    /// R346: an RPSAMP2 file's slow frames are profiled apart, every
    /// sample, and the run's picture takes one in N of them as of any
    /// frame; a mark is never named as code.
    #[test]
    fn slow_frames_are_reported_apart_and_thinned_into_the_runs_picture() {
        let code = Code::of(vec![(
            "server",
            vec![
                sym(0x1000, 0x100, "CBaseMonster::RunAI"),
                sym(0x2000, 0x100, "PM_Move"),
            ],
        )]);
        // the play: 3 one-in-N samples, a slow frame of 4 (60 ms), 1 more
        let mut pairs: Vec<(u32, u32)> = vec![(0x2004, 0), (0x2004, 0), (0x1004, 0)];
        pairs.push((SLOW_MARK, 4 | 60 << 16));
        pairs.extend([(0x1004, 0); 4]);
        pairs.push((0x2004, 0));
        let mut b = MAGIC2.to_vec();
        let at = [0, 0, 0, 0, pairs.len() as u32];
        for w in [1000, pairs.len() as u32, 0]
            .iter()
            .chain(at.iter())
            .chain([2u32, 50_000].iter())
        {
            b.extend_from_slice(&w.to_le_bytes());
        }
        for (p, l) in &pairs {
            b.extend_from_slice(&p.to_le_bytes());
            b.extend_from_slice(&l.to_le_bytes());
        }
        let s = parse(&b).unwrap();
        assert_eq!((s.keep, s.slow_us), (2, 50_000));
        let r = report(&s, &code, 10);
        assert!(r.contains("one in 2 kept"), "{r}");
        // the run's picture: 4 plain + 2 of the slow frame's 4 (every 2nd)
        assert!(
            r.contains("== the play (step 4 to 5): 6 samples, 12 ms"),
            "{r}"
        );
        let slow = r.split("its slow frames only").nth(1).unwrap();
        assert!(
            slow.contains("1 frames of 50 ms or more, 60 ms on average, 4 samples"),
            "{slow}"
        );
        assert!(
            slow.contains("100.0%       4  server: CBaseMonster::RunAI"),
            "{slow}"
        );
        assert!(!r.contains("0xffffffff"), "{r}");
    }

    #[test]
    fn helpers_are_the_float_division_and_copy_routines() {
        for f in [
            "engine: __aeabi_fmul",
            "client: __addsf3",
            "engine: compiler_builtins::float::mul::__mulsf3",
            "engine: rp_fadd_asm",
            "engine: rp_fmul_rs",
            "engine: rp_hal_mem::float::mul_special",
            "engine: __divdi3",
            "runner: memcpy",
            "engine: memset",
        ] {
            assert!(helper(f), "{f}");
        }
        for f in [
            "engine: R_BuildLightMap",
            "engine: memcpy_like_but_not",
            "server: __cxa_guard_acquire",
        ] {
            assert!(!helper(f), "{f}");
        }
    }
}
