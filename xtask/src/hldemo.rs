//! `cargo xtask hl-demo-routes [folder]` (R782): the campaign bot taught
//! where to go by a person's run (the owner, 2026-12-13: "use something
//! kind of speed run stuff you can find online to teach gordon where to
//! go", and "not skip like half of the play through").
//!
//! Iterate, don't imitate (rule 0). Game bots learn a map from waypoints
//! a person lays by hand (HPB bot, jk_botti) or from a navigation mesh
//! (Source's nav files); tool-assisted runs replay a fixed input file on
//! Valve's own binary, which breaks the moment anything differs. Ours
//! reads the speedrun community's own recordings (GoldSrc demos, protocol
//! 5: the speedrun.com Half-Life "Glitchless Mod" run, every chapter in
//! order) as data with our own reader, and takes from each the player's
//! path through every map: the server's position each frame on the
//! ground, in water or on a ladder; the jumps that climb or cross a gap;
//! the drops; each press of use and where the eyes were. The path is cut
//! to its corners (Ramer-Douglas-Peucker at 16 units: a straight run of
//! 400 frames becomes two points, and no corner is cut by more than the
//! player's half-width) and given to the bot in its own route form
//! (`rpbot.txt`), the one the generated routes use, where it beats the
//! generated route. A demo's path is used only for a visit whose next map
//! is the full game's (a shortcut that skips maps is never taken: the
//! complete run plays every map), and whose path starts at the generated
//! route's entry and ends at its exit, which also proves the run's maps
//! are Valve's. Every other visit keeps its generated route. The demos
//! stay in local/ (never committed); nothing in them is ever run.

use std::fmt::Write as _;
use std::path::Path;

/// A demo's file header: magic, protocols, map, game folder, CRC and the
/// directory's offset.
const HEADER: usize = 544;
const MAGIC: &[u8; 8] = b"HLDEMO\0\0";
/// The demo protocol GoldSrc writes (Half-Life 1, Steam).
const PROTOCOL: i32 = 5;
/// A directory entry: type, title, flags, CD track, time, frames, offset,
/// length.
const ENTRY: usize = 92;
/// A network frame's demo info (the time, the view's parameters, the
/// player's command, the move variables, the view and its model) and the
/// channel's sequence numbers after it.
const INFO: usize = 436;
const SEQ: usize = 28;
/// Where each field sits in the demo info (the reference parameters start
/// at 4, the user command at 236, the move variables at 288).
const FRAMETIME: usize = 64;
const ONGROUND: usize = 84;
const WATER: usize = 88;
const SIMVEL: usize = 92;
const SIMORG: usize = 104;
const VIEW_Z: usize = 124;
const CMD_ANGLES: usize = 240;
const CMD_BUTTONS: usize = 266;
/// The player's buttons (Valve's `in_buttons.h`).
const IN_JUMP: u16 = 2;
const IN_DUCK: u16 = 4;
const IN_USE: u16 = 32;
/// The bot's room (`ports/xash/platform/bot_rp.c`): points and legs.
const BOT_POINTS: usize = 2000;
const BOT_LEGS: usize = 40;
/// Farther than this between two frames is a teleport, a load or a gap.
const JUMP: f32 = 160.0;
/// Corners kept to within this (the player's hull is 32 wide).
const TOLERANCE: f32 = 16.0;

/// One network frame's player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// The frame's length in seconds.
    pub dt: f32,
    /// The player's origin (the hull's middle) and velocity.
    pub org: [f32; 3],
    pub vel: [f32; 3],
    pub ground: bool,
    /// 0 dry, 1 feet, 2 waist, 3 under.
    pub water: i32,
    pub buttons: u16,
    /// The eyes above the origin (28 standing, 12 ducked).
    pub view_z: f32,
    /// Pitch, yaw, roll.
    pub angles: [f32; 3],
}

impl Sample {
    fn ducked(&self) -> bool {
        self.view_z < 20.0
    }

    /// The feet: the hull's floor (36 below the middle standing, 18
    /// ducked), the height the routes give.
    fn feet(&self) -> [f32; 3] {
        let down = if self.ducked() { 18.0 } else { 36.0 };
        [self.org[0], self.org[1], self.org[2] - down]
    }

    /// 64 units ahead of the eyes: what a press of use reaches.
    fn reach(&self) -> [f32; 3] {
        let (p, y) = (self.angles[0].to_radians(), self.angles[1].to_radians());
        let f = [p.cos() * y.cos(), p.cos() * y.sin(), -p.sin()];
        [
            self.org[0] + f[0] * 64.0,
            self.org[1] + f[1] * 64.0,
            self.org[2] + self.view_z + f[2] * 64.0,
        ]
    }
}

/// A stretch of play in one map.
#[derive(Debug, Default)]
pub struct Visit {
    pub map: String,
    pub samples: Vec<Sample>,
}

fn bytes(d: &[u8], at: usize, n: usize) -> Result<&[u8], String> {
    at.checked_add(n)
        .and_then(|end| d.get(at..end))
        .ok_or_else(|| format!("the demo ends at {} ({n} bytes wanted at {at})", d.len()))
}

fn word(d: &[u8], at: usize) -> Result<[u8; 4], String> {
    let b = bytes(d, at, 4)?;
    Ok([b[0], b[1], b[2], b[3]])
}

fn i32_at(d: &[u8], at: usize) -> Result<i32, String> {
    word(d, at).map(i32::from_le_bytes)
}

fn f32_at(d: &[u8], at: usize) -> Result<f32, String> {
    word(d, at).map(f32::from_le_bytes)
}

fn len_at(d: &[u8], at: usize) -> Result<usize, String> {
    let v = i32_at(d, at)?;
    usize::try_from(v).map_err(|_| format!("a negative length {v} at {at}"))
}

fn vec_at(d: &[u8], at: usize) -> Result<[f32; 3], String> {
    Ok([f32_at(d, at)?, f32_at(d, at + 4)?, f32_at(d, at + 8)?])
}

/// A fixed field's text: up to its first NUL.
fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).to_ascii_lowercase()
}

/// Every map a message names (`maps/<name>.bsp`: the server's resource
/// list when a map is entered).
fn maps_in(msg: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(k) = msg
        .get(i..)
        .and_then(|r| r.windows(5).position(|w| w == b"maps/"))
    {
        let at = i + k + 5;
        let name: Vec<u8> = msg[at..]
            .iter()
            .take(32)
            .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_')
            .copied()
            .collect();
        let tail = at + name.len();
        if !name.is_empty()
            && name.len() < 32
            && msg
                .get(tail..tail + 4)
                .is_some_and(|t| t.eq_ignore_ascii_case(b".bsp"))
        {
            out.push(String::from_utf8_lossy(&name).to_ascii_lowercase());
        }
        i = at;
    }
    out
}

/// A demo's visits in order: the header's map first, a new visit each
/// time the player moves into another map. A map's name comes in the
/// messages (its resource list) a few frames before the player is moved
/// there (16 to 19 in the run's demos): the visit changes at the move (the
/// first frame farther than [`JUMP`] from the last), or a second after the
/// name with none (two maps whose coordinates meet at the landmark).
///
/// # Errors
/// Not a protocol-5 demo, or a frame that runs past the file.
pub fn parse(d: &[u8]) -> Result<Vec<Visit>, String> {
    if bytes(d, 0, 8)? != MAGIC {
        return Err("not a GoldSrc demo (no HLDEMO)".into());
    }
    let proto = i32_at(d, 8)?;
    if proto != PROTOCOL {
        return Err(format!("demo protocol {proto}, not {PROTOCOL}"));
    }
    let mut visits = vec![Visit {
        map: text(bytes(d, 16, 260)?),
        samples: Vec::new(),
    }];
    let dir = len_at(d, 540)?;
    if dir < HEADER {
        return Err(format!("the directory at {dir}, inside the header"));
    }
    let n = len_at(d, dir)?;
    if !(1..=64).contains(&n) {
        return Err(format!("{n} directory entries"));
    }
    // the map named and not yet moved into, and the time since
    let mut pending: Option<(String, f32)> = None;
    let mut prev: Option<[f32; 3]> = None;
    for i in 0..n {
        let e = dir + 4 + i * ENTRY;
        // the loading segment's positions are the map left (its messages
        // still name the map entered)
        let loading = i32_at(d, e)? == 0;
        let off = len_at(d, e + 84)?;
        let end = off
            .checked_add(len_at(d, e + 88)?)
            .filter(|&end| end <= d.len())
            .ok_or_else(|| format!("segment {i} runs past the file"))?;
        let mut p = off;
        while p < end {
            let ty = *d.get(p).ok_or("a frame past the file")?;
            p += 9;
            match ty {
                0 | 1 => {
                    let info = bytes(d, p, INFO)?;
                    let s = Sample {
                        dt: f32_at(info, FRAMETIME)?,
                        org: vec_at(info, SIMORG)?,
                        vel: vec_at(info, SIMVEL)?,
                        ground: i32_at(info, ONGROUND)? != 0,
                        water: i32_at(info, WATER)?,
                        buttons: u16::from_le_bytes([info[CMD_BUTTONS], info[CMD_BUTTONS + 1]]),
                        view_z: f32_at(info, VIEW_Z)?,
                        angles: vec_at(info, CMD_ANGLES)?,
                    };
                    p += INFO + SEQ;
                    let ml = len_at(d, p)?;
                    p += 4;
                    for m in maps_in(bytes(d, p, ml)?) {
                        let here = visits.last().is_some_and(|v| v.map == m);
                        if here {
                            pending = None;
                        } else if pending.as_ref().is_none_or(|(p, _)| *p != m) {
                            pending = Some((m, 0.0));
                        }
                    }
                    p += ml;
                    let finite = s.org.iter().chain(&s.vel).all(|v| v.is_finite());
                    if !loading && finite {
                        let moved = prev.is_some_and(|q| dist(q, s.org) > JUMP);
                        if let Some((m, t)) = pending.as_mut() {
                            *t += s.dt.clamp(0.0, 0.1);
                            if moved || *t > 1.0 {
                                visits.push(Visit {
                                    map: core::mem::take(m),
                                    samples: Vec::new(),
                                });
                                pending = None;
                            }
                        }
                        if let Some(v) = visits.last_mut() {
                            v.samples.push(s);
                        }
                        prev = Some(s.org);
                    }
                }
                2 => {}
                5 => break,
                3 => p += 64,
                4 => p += 32,
                6 => p += 84,
                7 => p += 8,
                8 => p += 8 + len_at(d, p + 4)? + 16,
                9 => p += 4 + len_at(d, p)?,
                t => return Err(format!("frame type {t} at {}", p - 9)),
            }
        }
    }
    Ok(visits)
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn dist_h(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// The run's visits across its demos in order: a stray segment (one map,
/// under 5 s, not the map the last left off in: a segment redone) left
/// out, and a map continued across a segment's end joined into one visit.
pub fn join(demos: Vec<Vec<Visit>>) -> Vec<Visit> {
    let mut out: Vec<Visit> = Vec::new();
    for demo in demos {
        let secs: f32 = demo.iter().flat_map(|v| &v.samples).map(|s| s.dt).sum();
        let one_map = demo.iter().all(|v| v.map == demo[0].map);
        let stray = one_map && secs < 5.0 && out.last().is_some_and(|l| l.map != demo[0].map);
        if stray {
            continue;
        }
        for v in demo {
            match out.last_mut() {
                Some(l) if l.map == v.map => l.samples.extend(v.samples),
                _ => out.push(v),
            }
        }
    }
    out
}

/// A route point in the bot's words.
#[derive(Clone, Debug, PartialEq)]
pub struct Pt {
    pub at: [f32; 3],
    pub act: &'static str,
    /// Use pressed here, at this place.
    pub use_at: Option<[f32; 3]>,
}

/// The leading frames of a visit are the map left, the landmark's move
/// and a stale position while the map loads (0.3 s of it in the run's
/// demos): from after the last jump in its first second, then from the
/// first two frames that agree.
fn settled(s: &[Sample]) -> &[Sample] {
    let mut t = 0.0f32;
    let mut from = 0;
    for (i, w) in s.windows(2).enumerate() {
        t += w[0].dt.clamp(0.0, 0.1);
        if t > 1.0 {
            break;
        }
        if dist(w[0].org, w[1].org) > JUMP {
            from = i + 1;
        }
    }
    let s = &s[from..];
    let start = s
        .windows(2)
        .position(|w| dist(w[0].org, w[1].org) < 32.0)
        .unwrap_or(s.len());
    &s[start..]
}

/// The play with its redone stretches taken out: a jump back to where the
/// run already was (a segment played again from its save) cuts the path
/// back to that place.
///
/// # Errors
/// A jump to anywhere else: a teleport or a load the bot can't follow.
fn unlooped(s: &[Sample]) -> Result<Vec<Sample>, String> {
    let mut out: Vec<Sample> = Vec::with_capacity(s.len());
    for (i, x) in s.iter().enumerate() {
        if let Some(l) = out.last()
            && dist(l.org, x.org) > JUMP
        {
            let back = out
                .iter()
                .enumerate()
                .map(|(k, q)| (k, dist(q.org, x.org)))
                .fold((0, f32::MAX), |a, b| if b.1 < a.1 { b } else { a });
            if back.1 > 96.0 {
                return Err(format!(
                    "a teleport or a load {:.0}% of the way in",
                    100.0 * i as f32 / s.len() as f32
                ));
            }
            out.truncate(back.0);
        }
        out.push(*x);
    }
    Ok(out)
}

/// The distance from `p` to the segment `a`-`b`.
fn off_line(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    if l2 <= f32::EPSILON {
        return dist(p, a);
    }
    let t = ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / l2).clamp(0.0, 1.0);
    dist(p, [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t])
}

/// Ramer-Douglas-Peucker on `pts[a..=b]`: the points farther than `tol`
/// from the line between kept ones, marked in `keep`.
fn simplify(pts: &[Pt], a: usize, b: usize, tol: f32, keep: &mut [bool]) {
    let mut stack = vec![(a, b)];
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (mut far, mut at) = (0.0f32, a);
        for (i, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = off_line(p.at, pts[a].at, pts[b].at);
            if d > far {
                (far, at) = (d, i);
            }
        }
        if far > tol {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
}

/// The player's path through a visit, in the bot's points.
///
/// # Errors
/// Why the visit gives no route: too short, or a teleport inside (the bot
/// can't follow one).
pub fn path(v: &Visit) -> Result<Vec<Pt>, String> {
    let s = unlooped(settled(&v.samples))?;
    let s = s.as_slice();
    if s.len() < 30 {
        return Err(format!("{} frames", s.len()));
    }
    // every frame on something (the ground, water, a ladder), its move;
    // forced points: the moves' changes, the takeoffs that climb or cross
    // a gap, the landings of a drop, the presses of use
    let mut pts: Vec<Pt> = Vec::new();
    let mut forced: Vec<bool> = Vec::new();
    let mut takeoff: Option<(usize, [f32; 3])> = None;
    // the fall's slope touches: its downward speed cut by more than 150
    // units a second in a frame, which gravity never does (c1a1c's shaft:
    // 805 to 243, then 1,475 to 380, the runner sliding 2,264 down unhurt)
    let mut slid = false;
    let mut used: Option<[f32; 3]> = None;
    for (i, x) in s.iter().enumerate() {
        let next = s.get(i + 1);
        let gravity = 800.0 * x.dt.max(0.001);
        let climbing = !x.ground
            && x.water < 2
            && x.vel[2].abs() > 40.0
            && x.vel[0].hypot(x.vel[1]) < 150.0
            && next.is_some_and(|n| (n.vel[2] - x.vel[2]).abs() < 0.25 * gravity);
        let act = if x.water >= 2 {
            "swim"
        } else if climbing {
            "climb"
        } else if x.ground && (x.buttons & IN_DUCK != 0 || x.ducked()) {
            "crouch"
        } else if x.ground {
            "walk"
        } else {
            // in the air: where it left the ground is kept
            if takeoff.is_some() && i > 0 && !s[i - 1].ground && x.vel[2] - s[i - 1].vel[2] > 150.0
            {
                slid = true;
            }
            if takeoff.is_none() && pts.last().is_some() && x.buttons & IN_JUMP != 0 {
                takeoff = Some((pts.len() - 1, pts[pts.len() - 1].at));
            } else if takeoff.is_none() && pts.last().is_some() {
                takeoff = Some((usize::MAX, pts[pts.len() - 1].at));
            }
            continue;
        };
        let at = x.feet();
        let mut act = act;
        let mut this_forced = pts.last().is_none_or(|p| p.act != act);
        if let Some((k, from)) = takeoff.take() {
            let climbs = at[2] > from[2] + 20.0;
            let gap = dist_h(at, from) > 140.0 && at[2] > from[2] - 40.0;
            // a jump is its landing, as the generated routes write it and
            // the bot reads it (jumping as it nears the point, the gap
            // measured from the point before): written at the takeoff,
            // the bot jumped 120 units short of the takeoff and met the
            // ledge with none (K13, c1a1's vent, 38 units up)
            if k != usize::MAX && (climbs || gap) {
                forced[k] = true;
                act = "jump";
                this_forced = true;
            }
            let slide = std::mem::take(&mut slid);
            if at[2] < from[2] - 64.0 {
                this_forced = true;
                pts.push(Pt {
                    at,
                    act: if slide { "slide" } else { "drop" },
                    use_at: None,
                });
                forced.push(true);
                continue;
            }
        }
        let mut use_at = None;
        if x.buttons & IN_USE != 0 && i > 0 && s[i - 1].buttons & IN_USE == 0 {
            let r = x.reach();
            // one press for a place (a run presses use again and again)
            if used.is_none_or(|u| dist(u, r) > 64.0) {
                use_at = Some(r);
                used = Some(r);
                this_forced = true;
            }
        }
        if this_forced && let Some(f) = forced.last_mut() {
            // the move's change: the last point of the old move kept too
            *f = true;
        }
        pts.push(Pt { at, act, use_at });
        forced.push(this_forced);
    }
    if pts.len() < 2 {
        return Err("no frame on the ground".into());
    }
    let last = pts.len() - 1;
    forced[0] = true;
    forced[last] = true;
    let mut tol = TOLERANCE;
    loop {
        let mut keep = forced.clone();
        let marks: Vec<usize> = (0..pts.len()).filter(|&i| forced[i]).collect();
        for w in marks.windows(2) {
            simplify(&pts, w[0], w[1], tol, &mut keep);
        }
        let out: Vec<Pt> = pts
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(p, _)| p.clone())
            .collect();
        let mut out = cut_loops(out);
        // the bot's legs: at most its room, the presses after dropped
        let mut legs = 0;
        for p in &mut out {
            if p.use_at.is_some() {
                legs += 1;
                if legs > BOT_LEGS {
                    p.use_at = None;
                }
            }
        }
        if out.len() <= BOT_POINTS || tol > 512.0 {
            return Ok(out);
        }
        tol *= 2.0;
    }
}

/// The runner's hesitations taken out (K13: c1a0e's taught route climbed
/// the ladder at 2168 730 three times, up, down and up again, as the
/// speedrunner did, and the bot followed every climb down, put on six
/// times): when the path comes back within 48 units of a place it left,
/// and the stretch between went more than 96 units away doing nothing but
/// move (walk, crouch, climb, drop, jump: no use, lift or door, which a
/// round trip to a button needs), the stretch is cut and the path goes on
/// from the place.
fn cut_loops(p: Vec<Pt>) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(p.len());
    for x in p {
        let back = out.iter().position(|q| dist(q.at, x.at) < 48.0);
        if let Some(k) = back {
            let stretch = &out[k + 1..];
            if !stretch.is_empty()
                && stretch.iter().all(|q| {
                    q.use_at.is_none()
                        && matches!(
                            q.act,
                            "walk" | "crouch" | "climb" | "drop" | "slide" | "jump"
                        )
                })
                && stretch.iter().any(|q| dist(q.at, out[k].at) > 96.0)
            {
                out.truncate(k + 1);
            }
        }
        out.push(x);
    }
    out
}

/// One visit of the generated routes, as written.
struct Ours<'a> {
    map: &'a str,
    from: &'a str,
    to: &'a str,
    /// Its `map`, `reached` and `note` lines.
    head: Vec<&'a str>,
    /// Its points and legs.
    body: Vec<&'a str>,
}

impl Ours<'_> {
    fn first(&self) -> Option<[f32; 3]> {
        self.body
            .iter()
            .find(|l| !l.trim_start().starts_with("then"))
            .and_then(|l| point(l))
    }

    fn last_leg(&self) -> Option<&str> {
        self.body
            .iter()
            .rev()
            .find(|l| l.trim_start().starts_with("then"))
            .copied()
    }

    fn exit(&self) -> Option<[f32; 3]> {
        self.last_leg()
            .and_then(|l| l.split(" at ").nth(1))
            .and_then(point)
    }
}

fn point(l: &str) -> Option<[f32; 3]> {
    let mut w = l.split_whitespace().map(str::parse::<f32>);
    Some([w.next()?.ok()?, w.next()?.ok()?, w.next()?.ok()?])
}

fn ours(text: &str) -> Vec<Ours<'_>> {
    let mut out: Vec<Ours> = Vec::new();
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("map ") {
            let w: Vec<&str> = rest.split_whitespace().collect();
            out.push(Ours {
                map: w.first().copied().unwrap_or(""),
                from: w.get(2).copied().unwrap_or(""),
                to: w.get(4).copied().unwrap_or(""),
                head: vec![l],
                body: Vec::new(),
            });
        } else if let Some(v) = out.last_mut() {
            if v.body.is_empty() && !l.starts_with("  ") {
                v.head.push(l);
            } else {
                v.body.push(l);
            }
        }
    }
    out
}

/// What became of a visit of the generated routes.
pub struct Merged {
    pub text: String,
    /// map, from, to, and the route given: the demo's, or why not.
    pub rows: Vec<(String, String, String, String)>,
}

fn fmt_pt(out: &mut String, p: &Pt) {
    let _ = writeln!(
        out,
        "  {:.0} {:.0} {:.0} {}",
        p.at[0], p.at[1], p.at[2], p.act
    );
    if let Some(u) = p.use_at {
        let _ = writeln!(
            out,
            "  then use demo at {:.0} {:.0} {:.0}",
            u[0], u[1], u[2]
        );
    }
}

/// The demo's nearest point to `g`, and how far.
fn nearest(p: &[Pt], g: [f32; 3]) -> (usize, f32) {
    p.iter()
        .enumerate()
        .map(|(k, q)| (k, dist(q.at, g)))
        .fold((0, f32::MAX), |a, b| if b.1 < a.1 { b } else { a })
}

/// Where a demo's path meets a generated route closer than this.
const MEET: f32 = 96.0;

/// How a demo's path goes into a generated route: the route's body to its
/// line `head` (the first of its points the path meets, at the path's
/// point `from`), the path to its point `to`, then the route's body from
/// its line `tail` (where the path comes back to it), or none (the path
/// ends at the exit).
struct Splice {
    head: usize,
    from: usize,
    to: usize,
    tail: Option<usize>,
}

/// The splice of `p` into the generated route `v`, or why none.
fn splice(v: &Ours, p: &[Pt]) -> Result<Splice, String> {
    // what the game needs and a speedrun may skip (the HEV suit: runners
    // glitch past c1a0d's airlock without it): the generated route is kept
    // to it, and the demo's path joins only after (K13 PC: the taught
    // c1a0d ran past the suit, the airlock stayed shut)
    let kept = v
        .body
        .iter()
        .rposition(|l| l.trim_start().starts_with("then touch the HEV suit"))
        .map_or(0, |i| i + 1);
    let pts: Vec<(usize, [f32; 3])> = v
        .body
        .iter()
        .enumerate()
        .skip(kept)
        .filter(|(_, l)| !l.trim_start().starts_with("then"))
        .filter_map(|(i, l)| point(l).map(|g| (i, g)))
        .collect();
    let Some(&(_, start)) = pts.first() else {
        if kept > 0 {
            return Err("the HEV suit is the generated route's last stop".into());
        }
        // no generated route: the path whole, unchecked
        return Ok(Splice {
            head: 0,
            from: 0,
            to: p.len() - 1,
            tail: None,
        });
    };
    let Some((gi, head, from)) = pts.iter().enumerate().find_map(|(gi, &(li, g))| {
        let (k, d) = nearest(p, g);
        (d < MEET).then_some((gi, li, k))
    }) else {
        let (_, d) = nearest(p, start);
        return Err(format!(
            "the demo's path never meets the generated route ({d:.0} units from its entry)"
        ));
    };
    let last = p[p.len() - 1].at;
    let at_exit = v
        .exit()
        .is_none_or(|x| (x[2] - last[2]).abs() < 192.0 && dist_h(last, x) < 256.0);
    let (to, tail) = if at_exit {
        (p.len() - 1, None)
    } else {
        // back onto the route at its last point the path meets, past the first
        pts.iter()
            .skip(gi + 1)
            .rev()
            .find_map(|&(li, g)| {
                let (k, d) = nearest(p, g);
                (d < MEET && k > from).then_some((k, Some(li)))
            })
            .ok_or("the demo's path ends away from the exit and never comes back to the generated route")?
    };
    if to <= from + 1 {
        return Err("the demo's path meets the generated route only at one place".into());
    }
    Ok(Splice {
        head,
        from,
        to,
        tail,
    })
}

/// The demo path's length between two of its points.
fn length(p: &[Pt]) -> f32 {
    p.windows(2).map(|w| dist(w[0].at, w[1].at)).sum()
}

/// The generated routes with the demo's path spliced into each visit's
/// where the run leads to the same next map: the route followed till it
/// meets the path, the path to the exit (or till it comes back to the
/// route, then the route's rest). A visit the run leaves by a shortcut, or
/// whose path never meets the route, keeps its generated route whole.
pub fn merge(generated: &str, run: &[Visit]) -> Merged {
    let paths: Vec<Result<Vec<Pt>, String>> = run.iter().map(path).collect();
    let mut text = String::new();
    let mut rows = Vec::new();
    for v in ours(generated) {
        let mut why = String::from("no demo visit");
        let mut best: Option<(f32, usize, Splice)> = None;
        for (j, d) in run.iter().enumerate() {
            if d.map != v.map {
                continue;
            }
            let to = run.get(j + 1).map_or("", |n| n.map.as_str());
            if to != v.to {
                why = format!(
                    "the demo goes on to {} (a shortcut)",
                    if to.is_empty() { "nothing" } else { to }
                );
                continue;
            }
            let p = match &paths[j] {
                Ok(p) => p,
                Err(e) => {
                    why = format!("the demo's path: {e}");
                    continue;
                }
            };
            match splice(&v, p) {
                Ok(sp) => {
                    // the most of the run's path; the visit from the same map
                    let from = j.checked_sub(1).map_or("", |i| run[i].map.as_str());
                    let score =
                        length(&p[sp.from..=sp.to]) * if from == v.from { 1.5 } else { 1.0 };
                    if best.as_ref().is_none_or(|b| score > b.0) {
                        best = Some((score, j, sp));
                    }
                }
                Err(e) => why = e,
            }
        }
        for h in &v.head {
            text.push_str(h);
            text.push('\n');
        }
        let Some((_, j, sp)) = best else {
            for b in &v.body {
                text.push_str(b);
                text.push('\n');
            }
            rows.push((
                v.map.into(),
                v.from.into(),
                v.to.into(),
                format!("generated ({why})"),
            ));
            continue;
        };
        let Ok(p) = &paths[j] else { continue };
        let taken = &p[sp.from..=sp.to];
        let _ = writeln!(
            text,
            "note the speedrun demo's path (R782): {} points",
            taken.len()
        );
        let has_route = v.first().is_some();
        if has_route {
            for b in &v.body[..=sp.head] {
                text.push_str(b);
                text.push('\n');
            }
        }
        for q in taken {
            fmt_pt(&mut text, q);
        }
        match (sp.tail, v.last_leg()) {
            (Some(t), _) => {
                for b in &v.body[t..] {
                    text.push_str(b);
                    text.push('\n');
                }
            }
            (None, Some(l)) => {
                text.push_str(l);
                text.push('\n');
            }
            (None, None) => {
                let l = taken[taken.len() - 1].at;
                let _ = writeln!(
                    text,
                    "  then change level at {:.0} {:.0} {:.0}",
                    l[0], l[1], l[2]
                );
            }
        }
        let how = match (has_route, sp.tail) {
            (false, _) => " (no generated route to check it by)",
            (true, Some(_)) => ", back on the generated route before the exit",
            (true, None) => "",
        };
        rows.push((
            v.map.into(),
            v.from.into(),
            v.to.into(),
            format!(
                "the demo's, {} points, {:.0} units{how}",
                taken.len(),
                length(taken)
            ),
        ));
    }
    Merged { text, rows }
}

/// The number in a demo's name (`scripted_12.dem` is 12), for the run's
/// order.
fn order(name: &str) -> u64 {
    name.chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(u64::MAX)
}

/// Reads every demo in `dir`, makes `target/hl-route/rpbot-demo.txt` from
/// the generated routes and the run, and gives the summary.
///
/// # Errors
/// No demos, a demo that won't read, or no generated routes.
pub fn run(root: &Path, dir: &Path) -> Result<String, String> {
    let routes = root.join("target").join("hl-route").join("rpbot.txt");
    let generated = std::fs::read_to_string(&routes)
        .map_err(|e| format!("{}: {e} (cargo xtask hl-route)", routes.display()))?;
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.to_ascii_lowercase().ends_with(".dem"))
        .collect();
    if names.is_empty() {
        return Err(format!("{}: no .dem files", dir.display()));
    }
    names.sort_by_key(|n| (order(n), n.clone()));
    let mut demos = Vec::new();
    let mut secs = 0.0f32;
    for n in &names {
        let f = dir.join(n);
        let len = std::fs::metadata(&f)
            .map_err(|e| format!("{n}: {e}"))?
            .len();
        if len > 1 << 30 {
            return Err(format!("{n}: {len} bytes, past the reader's 1 GiB"));
        }
        let d = std::fs::read(&f).map_err(|e| format!("{n}: {e}"))?;
        let v = parse(&d).map_err(|e| format!("{n}: {e}"))?;
        secs += v.iter().flat_map(|v| &v.samples).map(|s| s.dt).sum::<f32>();
        demos.push(v);
    }
    let visits = join(demos);
    let m = merge(&generated, &visits);
    let out = root.join("target").join("hl-route").join("rpbot-demo.txt");
    std::fs::write(&out, &m.text).map_err(|e| format!("{}: {e}", out.display()))?;
    let taken = m
        .rows
        .iter()
        .filter(|r| r.3.starts_with("the demo's"))
        .count();
    let mut md = String::new();
    let _ = writeln!(
        md,
        "# The campaign bot's routes taught by a speedrun (R782)\n"
    );
    let _ = writeln!(
        md,
        "`cargo xtask hl-demo-routes` (xtask/src/hldemo.rs): {} demos, {:.0} minutes of play, {} map visits in the run; \
         {taken} of the generated routes' {} visits take the demo's path, the rest keep their own (why, per visit, below). \
         The bot reads them from `target/hl-route/rpbot-demo.txt` (`cargo xtask hl-bot` takes it when it is newer than \
         `rpbot.txt`).\n",
        names.len(),
        secs / 60.0,
        visits.len(),
        m.rows.len()
    );
    let _ = writeln!(md, "| map | from | to | route |\n|---|---|---|---|");
    for (map, from, to, how) in &m.rows {
        let _ = writeln!(md, "| {map} | {from} | {to} | {how} |");
    }
    Ok(md)
}

#[cfg(test)]
mod tests {
    fn pt(x: f32, z: f32, act: &'static str) -> super::Pt {
        super::Pt {
            at: [x, 0.0, z],
            act,
            use_at: None,
        }
    }

    /// c1a0e's ladder: up, down, up again is cut to one climb; a round trip
    /// to a button (a use in it) is kept.
    #[test]
    fn hesitation_loops_are_cut_but_not_a_trip_to_a_button() {
        let ladder = vec![
            pt(0.0, 0.0, "walk"),
            pt(0.0, 200.0, "climb"),
            pt(0.0, 400.0, "climb"),
            pt(0.0, 200.0, "climb"),
            pt(0.0, 20.0, "climb"),
            pt(0.0, 400.0, "climb"),
            pt(300.0, 400.0, "walk"),
        ];
        let got: Vec<[f32; 3]> = super::cut_loops(ladder).iter().map(|p| p.at).collect();
        assert_eq!(
            got,
            vec![
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 20.0],
                [0.0, 0.0, 400.0],
                [300.0, 0.0, 400.0]
            ]
        );
        let mut button = vec![
            pt(0.0, 0.0, "walk"),
            pt(300.0, 0.0, "walk"),
            pt(10.0, 0.0, "walk"),
        ];
        button[1].use_at = Some([320.0, 0.0, 40.0]);
        assert_eq!(super::cut_loops(button.clone()), button);
    }

    use super::*;

    /// A demo of one playback segment: each frame the player at `org`,
    /// on the ground unless `air`, the buttons given; `msg` the frame's
    /// message.
    fn demo(frames: &[([f32; 3], bool, u16, &[u8])]) -> Vec<u8> {
        let v: Vec<_> = frames
            .iter()
            .map(|&(o, a, b, m)| (o, a, b, m, 0.0))
            .collect();
        demo_v(&v)
    }

    /// One test frame: origin, in the air, buttons, its messages, downward speed.
    type Frame<'a> = ([f32; 3], bool, u16, &'a [u8], f32);

    /// As [`demo`], each frame with its downward speed.
    fn demo_v(frames: &[Frame]) -> Vec<u8> {
        let mut seg = Vec::new();
        for &(org, air, buttons, msg, vz) in frames {
            seg.push(1u8);
            seg.extend_from_slice(&0f32.to_le_bytes());
            seg.extend_from_slice(&0u32.to_le_bytes());
            let mut info = vec![0u8; INFO];
            info[FRAMETIME..FRAMETIME + 4].copy_from_slice(&0.01f32.to_le_bytes());
            info[ONGROUND..ONGROUND + 4].copy_from_slice(&i32::from(!air).to_le_bytes());
            for (k, v) in org.iter().enumerate() {
                info[SIMORG + 4 * k..SIMORG + 4 * k + 4].copy_from_slice(&v.to_le_bytes());
            }
            info[SIMVEL + 8..SIMVEL + 12].copy_from_slice(&vz.to_le_bytes());
            info[VIEW_Z..VIEW_Z + 4].copy_from_slice(&28f32.to_le_bytes());
            info[CMD_BUTTONS..CMD_BUTTONS + 2].copy_from_slice(&buttons.to_le_bytes());
            seg.extend_from_slice(&info);
            seg.extend_from_slice(&[0u8; SEQ]);
            seg.extend_from_slice(&u32::try_from(msg.len()).unwrap().to_le_bytes());
            seg.extend_from_slice(msg);
        }
        seg.push(5);
        seg.extend_from_slice(&[0u8; 8]);
        let mut d = vec![0u8; HEADER];
        d[..8].copy_from_slice(MAGIC);
        d[8..12].copy_from_slice(&PROTOCOL.to_le_bytes());
        d[16..20].copy_from_slice(b"c1a1");
        let off = HEADER;
        d.extend_from_slice(&seg);
        let dir = d.len();
        d[540..544].copy_from_slice(&u32::try_from(dir).unwrap().to_le_bytes());
        d.extend_from_slice(&1i32.to_le_bytes());
        let mut e = vec![0u8; ENTRY];
        e[..4].copy_from_slice(&1i32.to_le_bytes());
        e[84..88].copy_from_slice(&u32::try_from(off).unwrap().to_le_bytes());
        e[88..92].copy_from_slice(&u32::try_from(seg.len()).unwrap().to_le_bytes());
        d.extend_from_slice(&e);
        d
    }

    /// An L: 40 frames east, 40 north, then a level change to c1a2 and 40
    /// frames there.
    fn ell() -> Vec<u8> {
        let mut f: Vec<([f32; 3], bool, u16, &[u8])> = Vec::new();
        for i in 0..40u8 {
            f.push(([f32::from(i) * 10.0, 0.0, 36.0], false, 0, b""));
        }
        for i in 0..40u8 {
            let m: &[u8] = if i == 20 { b"\x05xx" } else { b"" };
            f.push((
                [390.0, f32::from(i) * 10.0, 36.0],
                false,
                if i == 20 { IN_USE } else { 0 },
                m,
            ));
        }
        f.push(([5000.0, 0.0, 36.0], false, 0, b"..maps/c1a2.bsp\0"));
        for i in 0..40u8 {
            f.push(([1000.0 + f32::from(i) * 10.0, 0.0, 36.0], false, 0, b""));
        }
        demo(&f)
    }

    #[test]
    fn a_demo_reads_as_its_maps_and_the_player_s_frames() {
        let v = parse(&ell()).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].map.as_str(), v[0].samples.len()), ("c1a1", 80));
        assert_eq!((v[1].map.as_str(), v[1].samples.len()), ("c1a2", 41));
        assert_eq!(v[0].samples[45].org, [390.0, 50.0, 36.0]);
        assert!(v[0].samples[0].ground);
    }

    #[test]
    fn a_cut_or_bent_demo_is_refused_never_read_past() {
        let d = ell();
        for n in [0, 7, 600, d.len() / 2, d.len() - 1] {
            assert!(parse(&d[..n]).is_err(), "{n} bytes");
        }
        let mut bad = d.clone();
        bad[8] = 4;
        assert!(parse(&bad).unwrap_err().contains("protocol 4"));
        let mut huge = d;
        let dir = usize::try_from(i32::from_le_bytes([
            huge[540], huge[541], huge[542], huge[543],
        ]))
        .unwrap();
        huge[dir + 4 + 88..dir + 4 + 92].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(parse(&huge).is_err());
    }

    #[test]
    fn a_path_keeps_its_corners_and_its_presses_only() {
        let v = parse(&ell()).unwrap();
        let p = path(&v[0]).unwrap();
        let at: Vec<[f32; 3]> = p.iter().map(|q| q.at).collect();
        assert_eq!(
            at.first(),
            Some(&[0.0, 0.0, 0.0]),
            "the feet, 36 under the middle"
        );
        assert!(at.contains(&[390.0, 0.0, 0.0]), "the corner: {at:?}");
        assert_eq!(at.last(), Some(&[390.0, 390.0, 0.0]));
        assert!(p.len() <= 5, "80 frames on two lines: {at:?}");
        let used: Vec<&Pt> = p.iter().filter(|q| q.use_at.is_some()).collect();
        assert_eq!(used.len(), 1);
        assert_eq!(used[0].at, [390.0, 200.0, 0.0]);
    }

    #[test]
    fn a_map_s_name_ahead_of_the_move_leaves_the_frames_before_it_in_the_old_map() {
        let mut f: Vec<([f32; 3], bool, u16, &[u8])> = Vec::new();
        for i in 0..40u8 {
            let m: &[u8] = if i == 30 { b"maps/c1a2.bsp" } else { b"" };
            f.push(([f32::from(i) * 10.0, 0.0, 36.0], false, 0, m));
        }
        // a stale place while it loads, then the real one
        for _ in 0..5 {
            f.push(([7000.0, 7000.0, 36.0], false, 0, b""));
        }
        for i in 0..40u8 {
            f.push(([-500.0 + f32::from(i) * 10.0, 0.0, 36.0], false, 0, b""));
        }
        let v = parse(&demo(&f)).unwrap();
        assert_eq!((v[0].samples.len(), v[1].samples.len()), (40, 45));
        let p = path(&v[1]).unwrap();
        assert_eq!(
            p[0].at,
            [-500.0, 0.0, 0.0],
            "the stale place left out: {p:?}"
        );
    }

    #[test]
    fn a_redone_stretch_is_cut_back_to_where_it_was_played_again() {
        let mut f: Vec<([f32; 3], bool, u16, &[u8])> = Vec::new();
        for i in 0..40u8 {
            f.push(([f32::from(i) * 10.0, 0.0, 36.0], false, 0, b""));
        }
        // a wrong turn north, then the save loaded at x 200 and on east
        for i in 0..30u8 {
            f.push(([390.0, f32::from(i) * 10.0, 36.0], false, 0, b""));
        }
        for i in 0..40u8 {
            f.push(([200.0 + f32::from(i) * 10.0, 0.0, 36.0], false, 0, b""));
        }
        let v = parse(&demo(&f)).unwrap();
        let p = path(&v[0]).unwrap();
        assert!(
            p.iter().all(|q| q.at[1] == 0.0),
            "the wrong turn gone: {p:?}"
        );
        assert_eq!(p.last().map(|q| q.at), Some([590.0, 0.0, 0.0]));
    }

    #[test]
    fn a_teleport_inside_a_visit_gives_no_path() {
        // past the first second (a jump inside it is the map loading)
        let mut f: Vec<([f32; 3], bool, u16, &[u8])> = Vec::new();
        for i in 0..150u8 {
            f.push(([f32::from(i) * 2.0, 0.0, 36.0], false, 0, b""));
        }
        for i in 0..40u8 {
            f.push(([3000.0 + f32::from(i) * 10.0, 0.0, 36.0], false, 0, b""));
        }
        let v = parse(&demo(&f)).unwrap();
        assert!(path(&v[0]).unwrap_err().contains("teleport"));
    }

    #[test]
    fn a_jump_up_and_a_drop_are_kept() {
        let mut f: Vec<([f32; 3], bool, u16, &[u8])> = Vec::new();
        for i in 0..30u8 {
            f.push(([f32::from(i) * 10.0, 0.0, 36.0], false, 0, b""));
        }
        for i in 0..5u8 {
            f.push(([300.0 + f32::from(i) * 10.0, 0.0, 60.0], true, IN_JUMP, b""));
        }
        for i in 0..30u8 {
            f.push(([350.0 + f32::from(i) * 10.0, 0.0, 76.0], false, 0, b""));
        }
        for i in 0..5u8 {
            f.push(([650.0 + f32::from(i) * 10.0, 0.0, 30.0], true, 0, b""));
        }
        for i in 0..30u8 {
            f.push(([700.0 + f32::from(i) * 10.0, 0.0, -100.0], false, 0, b""));
        }
        let v = parse(&demo(&f)).unwrap();
        let p = path(&v[0]).unwrap();
        let acts: Vec<(&str, f32)> = p.iter().map(|q| (q.act, q.at[0])).collect();
        assert!(acts.contains(&("walk", 290.0)), "the takeoff: {acts:?}");
        assert!(
            acts.contains(&("jump", 350.0)),
            "the jump's landing: {acts:?}"
        );
        assert!(acts.contains(&("drop", 700.0)), "the landing: {acts:?}");
    }

    /// c1a1c's shaft: a fall whose speed is cut mid-air (a slope touched)
    /// is a slide; one gravity alone sets is a drop.
    #[test]
    fn a_fall_cut_short_by_slopes_is_a_slide() {
        let run = |cut: bool| {
            let mut f: Vec<Frame> = Vec::new();
            for i in 0..30u8 {
                f.push(([f32::from(i) * 10.0, 0.0, 36.0], false, 0, b"", 0.0));
            }
            for i in 0..20u8 {
                let vz = if cut && i == 10 {
                    -100.0
                } else {
                    -8.0 * f32::from(i) - 400.0
                };
                f.push((
                    [300.0 + f32::from(i) * 10.0, 0.0, 36.0 - f32::from(i) * 50.0],
                    true,
                    0,
                    b"",
                    vz,
                ));
            }
            for i in 0..30u8 {
                f.push((
                    [500.0 + f32::from(i) * 10.0, 0.0, -1000.0],
                    false,
                    0,
                    b"",
                    0.0,
                ));
            }
            let p = path(&parse(&demo_v(&f)).unwrap()[0]).unwrap();
            p.iter().find(|q| q.at[0] == 500.0).map(|q| q.act)
        };
        assert_eq!(run(true), Some("slide"));
        assert_eq!(run(false), Some("drop"));
    }

    #[test]
    fn the_demo_s_path_replaces_a_route_only_to_the_same_next_map() {
        let v = parse(&ell()).unwrap();
        let generated = "map c1a1 from (start) to c1a2\nreached true\n  0 0 0 walk\n  200 200 0 walk\n  then change level at 390 400 40\n\
                         map c1a2 from c1a1 to c1a3\nreached false\n  1000 0 0 walk\n  then change level at 1400 0 40\n";
        let m = merge(generated, &v);
        assert!(m.rows[0].3.starts_with("the demo's"), "{:?}", m.rows[0]);
        assert!(m.text.contains("note the speedrun demo's path (R782)"));
        assert!(m.text.contains("  390 0 0 walk\n"));
        assert!(m.text.contains("  then use demo at "));
        assert!(
            m.text.contains("  then change level at 390 400 40\n"),
            "the generated exit kept"
        );
        // c1a2's demo visit leads nowhere: the generated route kept whole
        assert!(m.rows[1].3.starts_with("generated"), "{:?}", m.rows[1]);
        assert!(m.text.ends_with("map c1a2 from c1a1 to c1a3\nreached false\n  1000 0 0 walk\n  then change level at 1400 0 40\n"));
    }

    #[test]
    fn the_path_is_spliced_in_where_it_meets_the_route_and_out_where_it_comes_back() {
        let v = parse(&ell()).unwrap();
        // the bot enters 200 south of where the run did: the route's own
        // way up to the path, then the path; the exit far past the path's
        // end, reached by the route's last points
        let generated = "map c1a1 from (start) to c1a2\nreached true\n  -200 -200 0 walk\n  then use button at -210 -200 40\n  \
                         -50 0 0 walk\n  200 0 0 walk\n  390 300 0 walk\n  900 300 0 crouch\n  then change level at 1000 300 40\n";
        let m = merge(generated, &v);
        assert!(
            m.rows[0].3.contains("back on the generated route"),
            "{:?}",
            m.rows[0]
        );
        let t = &m.text;
        let at = |w: &str| t.find(w).unwrap_or_else(|| panic!("{w:?} in {t}"));
        assert!(
            at("  -200 -200 0 walk") < at("  then use button at")
                && at("  then use button at") < at("  -50 0 0 walk")
        );
        assert!(
            at("  -50 0 0 walk") < at("  390 0 0 walk"),
            "the path after the route's first meeting"
        );
        assert!(
            at("  390 0 0 walk") < at("  390 300 0 walk")
                && at("  390 300 0 walk") < at("  900 300 0 crouch")
        );
        assert!(t.trim_end().ends_with("  then change level at 1000 300 40"));
        assert!(
            !t.contains("  200 0 0 walk"),
            "the route's middle the path replaces: {t}"
        );
    }

    #[test]
    fn a_shortcut_or_a_path_from_elsewhere_keeps_the_generated_route() {
        let v = parse(&ell()).unwrap();
        // the full game goes c1a1 -> c1a1b; the run's shortcut to c1a2 is not taken
        let skip = "map c1a1 from (start) to c1a1b\nreached true\n  0 0 0 walk\n  then change level at 390 400 40\n";
        let m = merge(skip, &v);
        assert!(m.rows[0].3.contains("shortcut"), "{:?}", m.rows[0]);
        // a route entered far from where the run passes: not the same map
        let far = "map c1a1 from (start) to c1a2\nreached true\n  9000 9000 0 walk\n  9100 9000 0 walk\n  then change level at 390 400 40\n";
        assert!(
            merge(far, &v).rows[0].3.contains("never meets"),
            "{:?}",
            merge(far, &v).rows[0]
        );
    }

    #[test]
    fn a_stray_redone_segment_is_left_out_and_a_map_across_segments_joined() {
        let one = |map: &str, x: f32, n: u8| Visit {
            map: map.into(),
            samples: (0..n)
                .map(|i| Sample {
                    dt: 0.01,
                    org: [x + f32::from(i), 0.0, 0.0],
                    vel: [0.0; 3],
                    ground: true,
                    water: 0,
                    buttons: 0,
                    view_z: 28.0,
                    angles: [0.0; 3],
                })
                .collect(),
        };
        let run = join(vec![
            vec![one("c1a2", 0.0, 100), one("c1a2a", 0.0, 100)],
            vec![one("c1a1c", 0.0, 100)],
            vec![one("c1a2a", 100.0, 100), one("c1a2b", 0.0, 10)],
        ]);
        let maps: Vec<(&str, usize)> = run
            .iter()
            .map(|v| (v.map.as_str(), v.samples.len()))
            .collect();
        assert_eq!(maps, [("c1a2", 100), ("c1a2a", 200), ("c1a2b", 10)]);
    }
}
