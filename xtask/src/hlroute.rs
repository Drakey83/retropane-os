//! `cargo xtask hl-route`: each Half-Life campaign map's route for the
//! campaign bot (the roadmap's 7h7, R737; design/hl-campaign-test.md "The
//! campaign bot"). Read from the game folder, written to `target/hl-route`
//! (the routes are worked from Valve's maps, so they stay out of the
//! repository; the summary of how many maps have one goes into
//! `docs/reports/hl-campaign/routes.md`).
//!
//! For each map:
//! - **Where the player enters and leaves:** the campaign is walked through
//!   the maps' own `trigger_changelevel`s from `c0a0`'s start, every map
//!   visited from a real entry (the landmark carries the position across,
//!   as the engine does), to the trigger that leads on.
//! - **Where the player can stand:** the map's own collision hulls (hull 1,
//!   the standing player's box, and hull 3, the ducked one, both built into
//!   every BSP by the map compiler) sampled on a 16-unit grid; every floor
//!   found, standing or crouch only.
//! - **How the user moves:** walks and steps (18 units, the engine's step),
//!   jumps (45), drops, crouching through vents, ladders (`func_ladder`),
//!   lifts (`func_plat`), swimming up, doors and breakables crossed.
//! - **What opens the way:** a door only a trigger opens is traced back
//!   through its chain (`multi_manager`, `trigger_relay`, `multisource`, a
//!   door's `master` and the rest) to the button to press or the trigger to
//!   walk into, and that goes on the route first.
//!
//! Iterate: no bot plays Half-Life's single-player campaign: deathmatch
//! bots (HPB bot, jk_botti) walk waypoint graphs placed by hand or learned
//! from players and know nothing of buttons or locked doors, and speedrun
//! scripts finish the game on exploits and only on Valve's GoldSrc builds.
//! Ours works every route out from the map itself, the same collision hulls
//! the engine moves the player through and the maps' own trigger chains,
//! so it needs no hand-placed points, covers every campaign map, and would
//! route a mod's maps as well; where it can't, the map is said by name.

use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::path::Path;

type V3 = [f32; 3];

/// The grid's step (units). In the hull a passage the user fits through
/// is only as wide as it is less the 32 (a 40-wide pipe leaves 8): an
/// 8-unit grid samples every passage at least 8 wide in the hull, where
/// 16 (the first try) missed half the narrow pipes and doorways.
const CELL: f32 = 8.0;
/// The engine's step height (`sv_stepsize`).
const STEP: f32 = 18.0;
/// A standing jump's height (Half-Life's 45; a crouch jump reaches more).
const JUMP: f32 = 45.0;
/// Running speed (`sv_maxspeed`), jump speed up (a 45-unit jump under
/// `sv_gravity` 800) and gravity.
const RUN: f32 = 320.0;
const JUMP_V: f32 = 268.3;
const GRAVITY: f32 = 800.0;
/// How near a button's centre the player must be to use it
/// (`PLAYER_SEARCH_RADIUS`, 64, less a margin).
const USE_REACH: f32 = 60.0;
/// Hull half heights: 1 standing, 3 ducked.
const HALF: [f32; 4] = [0.0, 36.0, 0.0, 18.0];
/// Hull half widths.
const WIDE: [f32; 4] = [0.0, 16.0, 32.0, 16.0];

// ---- the BSP (version 30) ----

#[derive(Clone, Copy, Debug)]
struct Plane {
    n: V3,
    d: f32,
}

#[derive(Clone, Copy, Debug)]
struct ClipNode {
    plane: u32,
    kids: [i16; 2],
}

/// A brush model: model 0 the world, the rest the moving and breaking
/// parts (doors, lifts, walls that toggle).
#[derive(Clone, Copy, Debug)]
pub struct Model {
    pub mins: V3,
    pub maxs: V3,
    head: [i32; 4],
}

/// One entity's keys, in the order the map gives them.
#[derive(Clone, Debug, Default)]
pub struct Ent {
    pub pairs: Vec<(String, String)>,
}

impl Ent {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn class(&self) -> &str {
        self.get("classname").unwrap_or("")
    }
    fn flags(&self) -> u32 {
        self.get("spawnflags")
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }
    fn v3(&self, key: &str) -> Option<V3> {
        let mut it = self.get(key)?.split_whitespace().map(str::parse::<f32>);
        Some([it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?])
    }
    fn origin(&self) -> V3 {
        self.v3("origin").unwrap_or([0.0; 3])
    }
    /// The brush model it uses (`"model" "*12"`).
    fn model(&self) -> Option<usize> {
        self.get("model")?.strip_prefix('*')?.parse().ok()
    }
}

/// A map: the planes, the collision hulls' nodes, the models, the entities.
pub struct Bsp {
    planes: Vec<Plane>,
    clip: Vec<ClipNode>,
    pub models: Vec<Model>,
    pub ents: Vec<Ent>,
}

fn rd_i32(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn rd_f32(b: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn rd_i16(b: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

/// One lump's bytes, every length checked.
fn lump(b: &[u8], n: usize, size: usize) -> Result<&[u8], String> {
    let off = rd_i32(b, 4 + 8 * n).ok_or("header cut short")?;
    let len = rd_i32(b, 8 + 8 * n).ok_or("header cut short")?;
    let (off, len) = (
        usize::try_from(off).map_err(|_| format!("lump {n}: offset below 0"))?,
        usize::try_from(len).map_err(|_| format!("lump {n}: length below 0"))?,
    );
    let s = b
        .get(off..off.checked_add(len).ok_or("lump past the end")?)
        .ok_or_else(|| format!("lump {n} past the file's end"))?;
    if size > 1 && len % size != 0 {
        return Err(format!(
            "lump {n}: {len} bytes, not a whole number of {size}-byte records"
        ));
    }
    Ok(s)
}

impl Bsp {
    /// Read a map file. Every offset, length and index is checked: a bad
    /// file is an error, never a panic.
    pub fn parse(b: &[u8]) -> Result<Bsp, String> {
        let v = rd_i32(b, 0).ok_or("too short for a BSP")?;
        if v != 30 {
            return Err(format!("BSP version {v}, not 30 (Half-Life's)"));
        }
        let pl = lump(b, 1, 20)?;
        let planes = (0..pl.len() / 20)
            .map(|i| {
                let o = i * 20;
                Plane {
                    n: [
                        rd_f32(pl, o).unwrap_or(0.0),
                        rd_f32(pl, o + 4).unwrap_or(0.0),
                        rd_f32(pl, o + 8).unwrap_or(0.0),
                    ],
                    d: rd_f32(pl, o + 12).unwrap_or(0.0),
                }
            })
            .collect::<Vec<_>>();
        let cl = lump(b, 9, 8)?;
        let clip = (0..cl.len() / 8)
            .map(|i| {
                let o = i * 8;
                ClipNode {
                    plane: rd_i32(cl, o).unwrap_or(0) as u32,
                    kids: [
                        rd_i16(cl, o + 4).unwrap_or(-2),
                        rd_i16(cl, o + 6).unwrap_or(-2),
                    ],
                }
            })
            .collect::<Vec<_>>();
        for (i, c) in clip.iter().enumerate() {
            if c.plane as usize >= planes.len() {
                return Err(format!(
                    "clip node {i}: plane {} of {}",
                    c.plane,
                    planes.len()
                ));
            }
            for k in c.kids {
                if k >= 0 && k as usize >= clip.len() {
                    return Err(format!("clip node {i}: child {k} of {}", clip.len()));
                }
            }
        }
        let ml = lump(b, 14, 64)?;
        let models = (0..ml.len() / 64)
            .map(|i| {
                let o = i * 64;
                let f = |k: usize| rd_f32(ml, o + 4 * k).unwrap_or(0.0);
                Model {
                    mins: [f(0), f(1), f(2)],
                    maxs: [f(3), f(4), f(5)],
                    head: [
                        rd_i32(ml, o + 36).unwrap_or(-2),
                        rd_i32(ml, o + 40).unwrap_or(-2),
                        rd_i32(ml, o + 44).unwrap_or(-2),
                        rd_i32(ml, o + 48).unwrap_or(-2),
                    ],
                }
            })
            .collect::<Vec<_>>();
        if models.is_empty() {
            return Err("no world model".into());
        }
        // a model built without collision hulls (a compiler's "no clip"
        // brushes) points its heads past the clip nodes: it has nothing
        // to collide with, so it reads as empty (-1)
        let mut models = models;
        for m in &mut models {
            for h in &mut m.head[1..] {
                if *h >= 0 && *h as usize >= clip.len() {
                    *h = -1;
                }
            }
        }
        let el = lump(b, 0, 1)?;
        let text: String = el
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as char)
            .collect();
        Ok(Bsp {
            planes,
            clip,
            models,
            ents: parse_ents(&text),
        })
    }

    /// The contents at `p` in model `m`'s hull `hull` (the engine's
    /// `SV_HullPointContents`): -1 empty, -2 solid, -3 to -5 liquids,
    /// -6 sky.
    fn hull_contents(&self, m: usize, hull: usize, p: V3) -> i32 {
        let mut n = self.models[m].head[hull];
        let mut guard = 0;
        while n >= 0 {
            let c = self.clip[n as usize];
            let pl = self.planes[c.plane as usize];
            let d = pl.n[0] * p[0] + pl.n[1] * p[1] + pl.n[2] * p[2] - pl.d;
            n = i32::from(c.kids[usize::from(d < 0.0)]);
            guard += 1;
            if guard > 4096 {
                return -2;
            }
        }
        n
    }
}

/// The entity lump's text: `{ "key" "value" ... }` blocks.
pub fn parse_ents(text: &str) -> Vec<Ent> {
    let mut out = Vec::new();
    let mut cur: Option<Ent> = None;
    let mut strings = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                cur = Some(Ent::default());
                strings.clear();
            }
            '}' => {
                if let Some(e) = cur.take() {
                    out.push(e);
                }
                strings.clear();
            }
            '"' => {
                let mut s = String::new();
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    s.push(c);
                }
                strings.push(s);
                if strings.len() == 2 {
                    if let Some(e) = cur.as_mut() {
                        let v = strings.pop().unwrap_or_default();
                        let k = strings.pop().unwrap_or_default();
                        e.pairs.push((k, v));
                    }
                    strings.clear();
                }
            }
            _ => {}
        }
    }
    out
}

// ---- what is at a point ----

/// What the player's box meets at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Empty,
    Liquid,
    Solid,
    /// A brush entity's part: by entity number.
    Ent(usize),
}

/// How a brush entity takes part in moving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Blocks like a wall.
    Wall,
    /// Opens (by touch, use or a trigger): crossed on the route.
    Door,
    /// Broken through.
    Breakable,
    /// Ridden (`func_plat`): a floor where it is built, and a ride.
    Lift,
    /// A ladder's volume: climbed, not a floor.
    Ladder,
}

fn kind(e: &Ent, fired: &HashMap<String, Vec<usize>>) -> Option<Kind> {
    let f = e.flags();
    Some(match e.class() {
        "func_door" | "func_door_rotating" | "momentary_door" => Kind::Door,
        // spawnflag 1: only a trigger breaks it (shooting doesn't): a
        // door its chain opens, a wall if nothing fires it
        "func_breakable" if f & 1 != 0 => {
            if e.get("targetname").is_some_and(|n| fired.contains_key(n)) {
                Kind::Door
            } else {
                Kind::Wall
            }
        }
        "func_breakable" => Kind::Breakable,
        // spawnflag 128: a pushed crate that breaks too (c2a5d's stacks)
        "func_pushable" if f & 128 != 0 => Kind::Breakable,
        "func_plat" | "func_platrot" => Kind::Lift,
        "func_ladder" => Kind::Ladder,
        // starts off (not solid until switched on)
        "func_wall_toggle" if f & 1 != 0 => return None,
        // spawnflag 64: not solid
        "func_rotating" if f & 64 != 0 => return None,
        "func_wall"
        | "func_wall_toggle"
        | "func_pushable"
        | "func_train"
        | "func_tracktrain"
        | "func_rotating"
        | "func_pendulum"
        | "func_button"
        | "func_rot_button"
        | "momentary_rot_button"
        | "func_tank"
        | "func_tanklaser"
        | "func_tankrocket"
        | "func_tankmortar"
        | "func_guntarget"
        | "func_conveyor"
        | "func_recharge"
        | "func_healthcharger"
        | "func_trackchange"
        | "func_trackautochange" => Kind::Wall,
        _ => return None,
    })
}

/// A brush entity that takes part: its entity, model, offset and box.
#[derive(Clone, Copy, Debug)]
struct Part {
    ent: usize,
    model: usize,
    off: V3,
    kind: Kind,
    mins: V3,
    maxs: V3,
}

/// What the router asks of a level: its bounds, what is at a point, and
/// its entities' brush boxes. A map (`Level`) or a test's boxes.
pub trait Space: Sync {
    fn bounds(&self) -> (V3, V3);
    /// At `p` in hull 1 (standing) or 3 (ducked).
    fn hit(&self, hull: usize, p: V3) -> Hit;
    fn ents(&self) -> &[Ent];
    /// An entity's box in the world (a brush entity's model, moved by its
    /// origin; a point entity's origin).
    fn ent_box(&self, e: usize) -> (V3, V3);
    fn kind_of(&self, e: usize) -> Option<Kind>;
}

/// A map ready to route: the BSP and its parts, bucketed by 256 units.
pub struct Level {
    pub bsp: Bsp,
    parts: Vec<Part>,
    by_ent: HashMap<usize, usize>,
    buckets: HashMap<(i32, i32), Vec<usize>>,
}

const BUCKET: f32 = 256.0;

impl Level {
    pub fn new(bsp: Bsp) -> Level {
        let mut parts = Vec::new();
        let fired = firers(&bsp.ents);
        for (i, e) in bsp.ents.iter().enumerate() {
            let (Some(m), Some(k)) = (e.model(), kind(e, &fired)) else {
                continue;
            };
            if m == 0 || m >= bsp.models.len() {
                continue;
            }
            let off = e.origin();
            let md = bsp.models[m];
            parts.push(Part {
                ent: i,
                model: m,
                off,
                kind: k,
                mins: add(md.mins, off),
                maxs: add(md.maxs, off),
            });
        }
        let mut buckets: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut by_ent = HashMap::new();
        for (pi, p) in parts.iter().enumerate() {
            by_ent.insert(p.ent, pi);
            let (lo, hi) = (sub(p.mins, [32.0; 3]), add(p.maxs, [32.0; 3]));
            for bx in (lo[0] / BUCKET).floor() as i32..=(hi[0] / BUCKET).floor() as i32 {
                for by in (lo[1] / BUCKET).floor() as i32..=(hi[1] / BUCKET).floor() as i32 {
                    buckets.entry((bx, by)).or_default().push(pi);
                }
            }
        }
        Level {
            bsp,
            parts,
            by_ent,
            buckets,
        }
    }
}

impl Space for Level {
    fn bounds(&self) -> (V3, V3) {
        (self.bsp.models[0].mins, self.bsp.models[0].maxs)
    }
    fn hit(&self, hull: usize, p: V3) -> Hit {
        let w = match self.bsp.hull_contents(0, hull, p) {
            -1 => Hit::Empty,
            -5..=-3 => Hit::Liquid,
            _ => return Hit::Solid,
        };
        let key = (
            (p[0] / BUCKET).floor() as i32,
            (p[1] / BUCKET).floor() as i32,
        );
        if let Some(list) = self.buckets.get(&key) {
            let (hw, hh) = (WIDE[hull], HALF[hull]);
            for &pi in list {
                let pt = self.parts[pi];
                if p[0] < pt.mins[0] - hw
                    || p[0] > pt.maxs[0] + hw
                    || p[1] < pt.mins[1] - hw
                    || p[1] > pt.maxs[1] + hw
                    || p[2] < pt.mins[2] - hh
                    || p[2] > pt.maxs[2] + hh
                {
                    continue;
                }
                let c = self.bsp.hull_contents(pt.model, hull, sub(p, pt.off));
                if c != -1 {
                    return Hit::Ent(pt.ent);
                }
            }
        }
        w
    }
    fn ents(&self) -> &[Ent] {
        &self.bsp.ents
    }
    fn ent_box(&self, e: usize) -> (V3, V3) {
        match self.by_ent.get(&e) {
            Some(&pi) => (self.parts[pi].mins, self.parts[pi].maxs),
            None => {
                let ent = &self.bsp.ents[e];
                match ent.model().and_then(|m| self.bsp.models.get(m)) {
                    Some(md) if ent.model() != Some(0) => {
                        let o = ent.origin();
                        (add(md.mins, o), add(md.maxs, o))
                    }
                    _ => (ent.origin(), ent.origin()),
                }
            }
        }
    }
    fn kind_of(&self, e: usize) -> Option<Kind> {
        self.by_ent.get(&e).map(|&pi| self.parts[pi].kind)
    }
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dist(a: V3, b: V3) -> f32 {
    let d = sub(a, b);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}
fn centre(b: (V3, V3)) -> V3 {
    [
        (b.0[0] + b.1[0]) / 2.0,
        (b.0[1] + b.1[1]) / 2.0,
        (b.0[2] + b.1[2]) / 2.0,
    ]
}

// ---- where the player can be ----

/// A place to stand: a grid column and the floor's height.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub cx: i32,
    pub cy: i32,
    /// The floor (the player's feet).
    pub feet: f32,
    /// Only ducked fits here.
    pub crouch: bool,
    /// The brush entity the user stands on (a lift's platform), else
    /// `u32::MAX`.
    pub on: u32,
}

/// How a step of the route is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Act {
    Walk,
    Crouch,
    Jump,
    Drop,
    Climb,
    Lift(usize),
    Swim,
    Door(usize),
    Break(usize),
}

/// Every place to stand in a level, and the moves that aren't walking
/// (ladders, lifts, swimming up).
pub struct Nav {
    min: V3,
    pub nodes: Vec<Node>,
    cols: HashMap<(i32, i32), Vec<u32>>,
    extra: HashMap<u32, Vec<(u32, Act)>>,
    /// `trigger_gravity` zones: the box and the gravity's scale in it.
    gravity: Vec<((V3, V3), f32)>,
    /// He has the long jump module here (a chapter after the one it is
    /// picked up in): gap jumps are long jumps.
    pub long_jump: bool,
}

/// The long jump as the movement code makes it (pm_shared, physinfo "slj"
/// 1, ducking just begun): 560 units a second across, 299 up.
const LONG_RUN: f32 = 560.0;
const LONG_JUMP_V: f32 = 299.0;

/// Whether the player passes `h` when doors and breakables are counted
/// open (they are crossed on the route, not walked round).
fn open(s: &dyn Space, h: Hit) -> bool {
    match h {
        Hit::Empty | Hit::Liquid => true,
        Hit::Solid => false,
        Hit::Ent(e) => matches!(
            s.kind_of(e),
            Some(Kind::Door | Kind::Breakable | Kind::Ladder) | None
        ),
    }
}

impl Nav {
    /// Every floor of every column, found in the ducked hull (so vents are
    /// found too), each marked standing or crouch only.
    pub fn build(s: &dyn Space) -> Nav {
        let (min, max) = s.bounds();
        let nx = ((max[0] - min[0]) / CELL).ceil().max(1.0) as i32;
        let ny = ((max[1] - min[1]) / CELL).ceil().max(1.0) as i32;
        // A quarter of the PC's cores, 4 at most (RP_HL_THREADS to change
        // it): the user works on this PC while the bot runs (2026-12-14,
        // 16 threads held 81% of a 28-core PC for hours).
        let threads = std::env::var("RP_HL_THREADS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or_else(|| {
                std::thread::available_parallelism().map_or(2, |n| (n.get() / 4).clamp(1, 4))
            })
            .max(1);
        let rows: Vec<i32> = (0..ny).collect();
        let chunk = rows.len().div_ceil(threads).max(1);
        let found: Vec<Vec<Node>> = std::thread::scope(|sc| {
            let hs: Vec<_> = rows
                .chunks(chunk)
                .map(|ys| {
                    sc.spawn(move || {
                        let mut out = Vec::new();
                        for &cy in ys {
                            for cx in 0..nx {
                                floors(s, min, max, cx, cy, &mut out);
                            }
                        }
                        out
                    })
                })
                .collect();
            hs.into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        let nodes: Vec<Node> = found.into_iter().flatten().collect();
        let mut cols: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            cols.entry((n.cx, n.cy)).or_default().push(i as u32);
        }
        for v in cols.values_mut() {
            v.sort_by(|a, b| nodes[*a as usize].feet.total_cmp(&nodes[*b as usize].feet));
        }
        let mut nav = Nav {
            min,
            nodes,
            cols,
            extra: HashMap::new(),
            long_jump: false,
            gravity: (0..s.ents().len())
                .filter(|&e| s.ents()[e].class() == "trigger_gravity")
                .filter_map(|e| {
                    let g = s.ents()[e].get("gravity")?.trim().parse::<f32>().ok()?;
                    (g > 0.05 && g < 1.0).then(|| (s.ent_box(e), g))
                })
                .collect(),
        };
        nav.ladders_and_lifts(s);
        nav.swims(s);
        nav.teleports_and_pushes(s);
        nav
    }

    /// Xen's ways across: a `trigger_teleport` takes the user to its
    /// `info_teleport_destination` (exactly, as the engine does); a
    /// `trigger_push` throws the user (its speed along its direction,
    /// then the game's gravity, the flight stepped in the hull until it
    /// meets something) to the floor the user lands on.
    fn teleports_and_pushes(&mut self, s: &dyn Space) {
        let ents = s.ents();
        for e in 0..ents.len() {
            let ent = &ents[e];
            match ent.class() {
                "trigger_teleport" => {
                    let Some(t) = ent.get("target") else { continue };
                    let Some(dest) = ents
                        .iter()
                        .find(|x| x.get("targetname") == Some(t))
                        .map(Ent::origin)
                    else {
                        continue;
                    };
                    // the destination's origin is the (standing) origin
                    let land = add(dest, [0.0, 0.0, -36.0]);
                    let Some(&b) = self.near_below(land, 64.0, 128.0).first() else {
                        continue;
                    };
                    for a in self.touching(s.ent_box(e)) {
                        self.link(a, b, Act::Jump);
                    }
                }
                "trigger_push" => {
                    let speed = ent
                        .get("speed")
                        .and_then(|v| v.trim().parse::<f32>().ok())
                        .unwrap_or(100.0);
                    let dir = movedir(ent);
                    let from = self.touching(s.ent_box(e));
                    // one flight from the volume's middle floor
                    let Some(&a0) = from.first() else { continue };
                    let mut p = self.at(a0, 1);
                    let mut v = [dir[0] * speed, dir[1] * speed, dir[2] * speed];
                    let dt = 1.0 / 60.0;
                    let mut landed = None;
                    for _ in 0..(60 * 8) {
                        v[2] -= GRAVITY * dt;
                        let q = [p[0] + v[0] * dt, p[1] + v[1] * dt, p[2] + v[2] * dt];
                        if !matches!(s.hit(1, q), Hit::Empty | Hit::Liquid) {
                            landed = Some(p);
                            break;
                        }
                        p = q;
                    }
                    let Some(l) = landed else { continue };
                    let foot = add(l, [0.0, 0.0, -36.0]);
                    let Some(&b) = self.near_below(foot, 64.0, 200.0).first() else {
                        continue;
                    };
                    for a in from {
                        self.link(a, b, Act::Jump);
                    }
                }
                _ => {}
            }
        }
    }

    /// Gravity's scale at a point (1 outside every zone).
    fn gravity_at(&self, p: V3) -> f32 {
        self.gravity
            .iter()
            .find(|(b, _)| (0..3).all(|k| p[k] >= b.0[k] - 16.0 && p[k] <= b.1[k] + 16.0))
            .map_or(1.0, |z| z.1)
    }

    /// Floors under `p` (the feet) within `r` across and `down` below,
    /// nearest first.
    fn near_below(&self, p: V3, r: f32, down: f32) -> Vec<u32> {
        let mut v: Vec<(f32, u32)> = self
            .near(p, r + down)
            .into_iter()
            .filter_map(|i| {
                let f = self.feet(i);
                let across = (f[0] - p[0]).hypot(f[1] - p[1]);
                (across <= r && f[2] <= p[2] + 24.0 && f[2] >= p[2] - down)
                    .then(|| (across + (p[2] - f[2]).abs(), i))
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().map(|x| x.1).collect()
    }

    /// A node's origin in `hull`.
    pub fn at(&self, i: u32, hull: usize) -> V3 {
        let n = self.nodes[i as usize];
        [
            self.min[0] + (n.cx as f32 + 0.5) * CELL,
            self.min[1] + (n.cy as f32 + 0.5) * CELL,
            n.feet + HALF[hull] + 0.25,
        ]
    }
    /// A node's feet.
    pub fn feet(&self, i: u32) -> V3 {
        let mut p = self.at(i, 1);
        p[2] = self.nodes[i as usize].feet;
        p
    }
    fn hull(&self, i: u32) -> usize {
        if self.nodes[i as usize].crouch { 3 } else { 1 }
    }

    /// The nodes whose standing origin is within `r` of `p` (horizontal
    /// and vertical alike), nearest first.
    pub fn near(&self, p: V3, r: f32) -> Vec<u32> {
        let (cx0, cy0) = (
            ((p[0] - r - self.min[0]) / CELL).floor() as i32,
            ((p[1] - r - self.min[1]) / CELL).floor() as i32,
        );
        let (cx1, cy1) = (
            ((p[0] + r - self.min[0]) / CELL).floor() as i32,
            ((p[1] + r - self.min[1]) / CELL).floor() as i32,
        );
        let mut out = Vec::new();
        for cx in cx0..=cx1 {
            for cy in cy0..=cy1 {
                for &i in self.cols.get(&(cx, cy)).into_iter().flatten() {
                    let d = dist(self.at(i, self.hull(i)), p);
                    if d <= r {
                        out.push((d, i));
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.into_iter().map(|(_, i)| i).collect()
    }

    /// The nodes whose player box touches the box `b`.
    pub fn touching(&self, b: (V3, V3)) -> Vec<u32> {
        let (lo, hi) = b;
        let mut out = Vec::new();
        let cx0 = ((lo[0] - 16.0 - self.min[0]) / CELL).floor() as i32;
        let cx1 = ((hi[0] + 16.0 - self.min[0]) / CELL).floor() as i32;
        let cy0 = ((lo[1] - 16.0 - self.min[1]) / CELL).floor() as i32;
        let cy1 = ((hi[1] + 16.0 - self.min[1]) / CELL).floor() as i32;
        for cx in cx0..=cx1 {
            for cy in cy0..=cy1 {
                for &i in self.cols.get(&(cx, cy)).into_iter().flatten() {
                    let h = self.hull(i);
                    let o = self.at(i, h);
                    if o[0] + 16.0 >= lo[0]
                        && o[0] - 16.0 <= hi[0]
                        && o[1] + 16.0 >= lo[1]
                        && o[1] - 16.0 <= hi[1]
                        && o[2] + HALF[h] >= lo[2]
                        && o[2] - HALF[h] <= hi[2]
                    {
                        out.push(i);
                    }
                }
            }
        }
        out
    }

    fn link(&mut self, a: u32, b: u32, act: Act) {
        if a != b {
            self.extra.entry(a).or_default().push((b, act));
        }
    }

    fn ladders_and_lifts(&mut self, s: &dyn Space) {
        for e in 0..s.ents().len() {
            match s.kind_of(e) {
                Some(Kind::Ladder) => {
                    let (lo, hi) = s.ent_box(e);
                    let lo2 = [lo[0] - 32.0, lo[1] - 32.0, lo[2] - 60.0];
                    let hi2 = [hi[0] + 32.0, hi[1] + 32.0, hi[2] + 40.0];
                    let set: Vec<u32> = self
                        .touching((lo2, hi2))
                        .into_iter()
                        .filter(|&i| {
                            let f = self.nodes[i as usize].feet;
                            f >= lo2[2] && f <= hi2[2]
                        })
                        .collect();
                    for &a in &set {
                        for &b in &set {
                            let (fa, fb) =
                                (self.nodes[a as usize].feet, self.nodes[b as usize].feet);
                            if (fa - fb).abs() > STEP {
                                self.link(a, b, Act::Climb);
                            }
                        }
                    }
                }
                _ => {
                    if let Some(stops) = rides(s, e) {
                        self.ride(e, s.ent_box(e), &stops);
                    }
                }
            }
        }
    }

    /// Lift moves between every pair of a ride's stops: the floors beside
    /// and under the platform's top at each stop.
    fn ride(&mut self, e: usize, spawn: (V3, V3), stops: &[(V3, V3)]) {
        // the platform's floor where it is built: the floors standing on
        // it (a model's box reaches its rails and machinery too)
        let mut on: Vec<f32> = self
            .nodes
            .iter()
            .filter(|n| n.on == e as u32)
            .map(|n| n.feet)
            .collect();
        on.sort_by(f32::total_cmp);
        let top0 = on.get(on.len() / 2).copied().unwrap_or(spawn.1[2]);
        let sets: Vec<Vec<u32>> = stops
            .iter()
            .map(|&(lo, hi)| {
                let top = top0 + (lo[2] - spawn.0[2]);
                let area = (
                    [lo[0] - 32.0, lo[1] - 32.0, top - 40.0],
                    [hi[0] + 32.0, hi[1] + 32.0, top + 40.0],
                );
                self.touching(area)
                    .into_iter()
                    .filter(|&i| (self.nodes[i as usize].feet - top).abs() <= 24.0)
                    .collect()
            })
            .collect();
        if std::env::var_os("RP_ROUTE_WHY").is_some() {
            let sizes: Vec<usize> = sets.iter().map(Vec::len).collect();
            eprintln!(
                "      ride {e}: floor {top0:.0} ({} on it), stops {:?}, landings {sizes:?}",
                on.len(),
                stops.iter().map(|s| s.0[2] as i32).collect::<Vec<_>>()
            );
        }
        for (i, a) in sets.iter().enumerate() {
            for b in sets.iter().skip(i + 1) {
                for &x in a {
                    for &y in b {
                        self.link(x, y, Act::Lift(e));
                        self.link(y, x, Act::Lift(e));
                    }
                }
            }
        }
    }

    /// Swimming up: two floors of one column with only water and air
    /// between, the lower one under water.
    fn swims(&mut self, s: &dyn Space) {
        let cols: Vec<Vec<u32>> = self.cols.values().cloned().collect();
        for col in cols {
            for w in col.windows(2) {
                let (a, b) = (w[0], w[1]);
                let pa = self.at(a, 3);
                if s.hit(3, pa) != Hit::Liquid {
                    continue;
                }
                let top = self.at(b, 3)[2];
                let mut z = pa[2];
                let mut ok = true;
                while z < top {
                    if !matches!(s.hit(3, [pa[0], pa[1], z]), Hit::Empty | Hit::Liquid) {
                        ok = false;
                        break;
                    }
                    z += 8.0;
                }
                if ok {
                    self.link(a, b, Act::Swim);
                    self.link(b, a, Act::Swim);
                }
            }
        }
    }

    /// The moves out of node `a`: to the eight neighbouring columns
    /// (walk or step, crouch, jump, drop), then the extra ones. Each with
    /// the door or breakable crossed, if any.
    fn moves(&self, s: &dyn Space, a: u32, out: &mut Vec<(u32, Act, f32)>) {
        out.clear();
        let na = self.nodes[a as usize];
        // a jump's height: 45, more in a low-gravity zone
        let top = (JUMP / self.gravity_at(self.at(a, 1))).min(400.0);
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let Some(col) = self.cols.get(&(na.cx + dx, na.cy + dy)) else {
                continue;
            };
            // the floor reached: level or a step (nearest), else a drop
            // (the highest below), else a jump
            let mut level: Option<(f32, u32)> = None;
            let mut drop: Option<u32> = None;
            let mut jump: Option<u32> = None;
            for &b in col {
                let fb = self.nodes[b as usize].feet;
                let d = fb - na.feet;
                if d.abs() <= STEP {
                    if level.is_none_or(|(ld, _)| d.abs() < ld) {
                        level = Some((d.abs(), b));
                    }
                } else if d < -STEP {
                    drop = Some(b);
                } else if d <= top && jump.is_none() {
                    jump = Some(b);
                }
            }
            // every way into that column is tried: a blocked step there
            // must not hide the drop below it or the jump above
            let mut tries = Vec::new();
            if let Some((_, b)) = level {
                tries.push((b, Act::Walk));
            }
            // a drop falls only if no floor of that column is in the way:
            // none from its floor up to the feet
            let caught = col.iter().any(|&b| {
                let f = self.nodes[b as usize].feet;
                f <= na.feet && drop.is_some_and(|d| f > self.nodes[d as usize].feet)
            });
            if let (Some(b), false) = (drop, caught) {
                tries.push((b, Act::Drop));
            }
            if let Some(b) = jump {
                tries.push((b, Act::Jump));
            }
            for (b, act) in tries {
                if let Some((act, cost)) = self.passable(s, a, b, act) {
                    out.push((b, act, cost));
                }
            }
        }
        self.gap_jumps(s, a, out);
        // a crate or a grating under the user, broken: the floor below it
        if na.on != u32::MAX
            && crate_at(s, Hit::Ent(na.on as usize))
            && let Some(&b) = self.cols.get(&(na.cx, na.cy)).and_then(|col| {
                col.iter()
                    .rfind(|&&b| self.nodes[b as usize].feet < na.feet - 1.0)
            })
        {
            let d = dist(self.feet(a), self.feet(b));
            out.push((b, Act::Break(na.on as usize), d + 208.0));
        }
        if let Some(x) = self.extra.get(&a) {
            for &(b, act) in x {
                let d = dist(self.feet(a), self.feet(b));
                let c = match act {
                    Act::Lift(_) => d + 300.0,
                    Act::Climb => d * 2.0,
                    _ => d * 1.5,
                };
                out.push((b, act, c));
            }
        }
    }

    /// Running jumps over a gap: where the next column holds no floor near
    /// the height, the nearest floor further on that the jump's arc
    /// reaches (run 320 units/s, jump 268 up, gravity 800, as the game's
    /// defaults; with the long jump module 560 and 299), the arc checked
    /// clear in the hull.
    fn gap_jumps(&self, s: &dyn Space, a: u32, out: &mut Vec<(u32, Act, f32)>) {
        let (run, jump_v) = if self.long_jump {
            (LONG_RUN, LONG_JUMP_V)
        } else {
            (RUN, JUMP_V)
        };
        let na = self.nodes[a as usize];
        if na.crouch {
            return;
        }
        for (dx, dy) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let near = self.cols.get(&(na.cx + dx, na.cy + dy)).is_some_and(|c| {
                c.iter().any(|&b| {
                    let f = self.nodes[b as usize].feet;
                    f >= na.feet - 64.0 && f <= na.feet + STEP
                })
            });
            if near {
                continue;
            }
            let unit = if dx != 0 && dy != 0 {
                CELL * std::f32::consts::SQRT_2
            } else {
                CELL
            };
            // in a low-gravity zone (Xen) the same jump speed carries
            // the user higher and further (the jump's speed is fixed;
            // the gravity is scaled)
            let g = GRAVITY * self.gravity_at(self.at(a, 1));
            let reach = (run * 2.0 * jump_v / g).clamp(208.0, 2400.0);
            let (k0, k1) = ((48.0 / unit).ceil() as i32, (reach / unit).floor() as i32);
            'out: for k in k0..=k1 {
                let d = unit * k as f32;
                let t_end = d / run;
                let rise = |t: f32| jump_v * t - g / 2.0 * t * t;
                let Some(col) = self.cols.get(&(na.cx + dx * k, na.cy + dy * k)) else {
                    continue;
                };
                for &b in col {
                    let nb = self.nodes[b as usize];
                    let up = nb.feet - na.feet;
                    let top = jump_v * jump_v / (2.0 * g);
                    if nb.crouch || up > rise(t_end).min(top) || up < -200.0 {
                        continue;
                    }
                    // the arc clear, a sample every 4 units: no wall, and
                    // no door or breakable (those are crossed on foot,
                    // where the route can open them first)
                    let pa = self.at(a, 1);
                    let pb = self.at(b, 1);
                    let n = (d / 4.0).ceil() as i32;
                    for j in 1..=n {
                        let f = j as f32 / n as f32;
                        let z = pa[2] + rise(t_end * f).max(up.min(0.0) * f);
                        let p = [
                            pa[0] + (pb[0] - pa[0]) * f,
                            pa[1] + (pb[1] - pa[1]) * f,
                            z + 1.0,
                        ];
                        if !matches!(s.hit(1, p), Hit::Empty | Hit::Liquid) {
                            continue 'out;
                        }
                    }
                    out.push((b, Act::Jump, d + 64.0));
                    break 'out;
                }
            }
        }
    }

    /// Whether the player gets from `a` to its neighbour `b`, and how.
    fn passable(&self, s: &dyn Space, a: u32, b: u32, act: Act) -> Option<(Act, f32)> {
        let (na, nb) = (self.nodes[a as usize], self.nodes[b as usize]);
        let hull = if na.crouch || nb.crouch { 3 } else { 1 };
        let pa = self.at(a, hull);
        let pb = self.at(b, hull);
        // the height the move is made at: a step and a jump at the higher
        // floor (a jump also clears the space above the lower), a drop at
        // the upper floor's
        let z = match act {
            Act::Drop => pa[2],
            _ => pa[2].max(pb[2]),
        };
        if act == Act::Jump {
            let up = [pa[0], pa[1], pb[2] + 1.0];
            if !open(s, s.hit(hull, up)) {
                return None;
            }
        }
        let mut crossed: Option<Act> = None;
        for k in 1..=4 {
            let t = k as f32 / 4.0;
            let p = [
                pa[0] + (pb[0] - pa[0]) * t,
                pa[1] + (pb[1] - pa[1]) * t,
                z + 1.0,
            ];
            let h = s.hit(hull, p);
            if !open(s, h) {
                return None;
            }
            if let Hit::Ent(e) = h {
                match s.kind_of(e) {
                    Some(Kind::Door) => crossed = Some(Act::Door(e)),
                    Some(Kind::Breakable) => crossed = Some(Act::Break(e)),
                    _ => {}
                }
            }
        }
        let d = dist(self.feet(a), self.feet(b));
        let mut cost = d;
        let mut act = act;
        if hull == 3 && act == Act::Walk {
            act = Act::Crouch;
            cost *= 1.5;
        }
        match act {
            Act::Jump => cost += 32.0,
            Act::Drop => cost += 8.0,
            _ => {}
        }
        if let Some(c) = crossed {
            act = c;
            cost += if matches!(c, Act::Break(_)) {
                200.0
            } else {
                0.0
            };
        }
        Some((act, cost))
    }
}

/// An entity's direction of movement, as the engine's `SetMovedir`:
/// `angles` 0 -1 0 straight up, 0 -2 0 straight down, else from the
/// pitch and yaw.
fn movedir(e: &Ent) -> V3 {
    let a = e.v3("angles").unwrap_or_else(|| {
        match e.get("angle").and_then(|v| v.trim().parse::<f32>().ok()) {
            Some(x) if x == -1.0 || x == -2.0 => [0.0, x, 0.0],
            Some(y) => [0.0, y, 0.0],
            None => [0.0; 3],
        }
    });
    if a == [0.0, -1.0, 0.0] {
        return [0.0, 0.0, 1.0];
    }
    if a == [0.0, -2.0, 0.0] {
        return [0.0, 0.0, -1.0];
    }
    let (p, y) = (a[0].to_radians(), a[1].to_radians());
    [p.cos() * y.cos(), p.cos() * y.sin(), -p.sin()]
}

/// A ride's stops (the platform's box at each): a `func_train` at each
/// `path_corner` of its chain (Half-Life centres the train on the
/// corner), a door that moves up or down and is wide enough to stand on
/// (64 by 64 or more) at its two ends.
fn rides(s: &dyn Space, e: usize) -> Option<Vec<(V3, V3)>> {
    let ents = s.ents();
    let ent = &ents[e];
    let (lo, hi) = s.ent_box(e);
    match ent.class() {
        "func_plat" | "func_platrot" => {
            // built at its top (pos1); `height` down to pos2 (a negative
            // one: up), else its own height less 8
            let h = ent
                .get("height")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|h| *h != 0.0)
                .unwrap_or(hi[2] - lo[2] - 8.0);
            Some(vec![
                (lo, hi),
                (add(lo, [0.0, 0.0, -h]), add(hi, [0.0, 0.0, -h])),
            ])
        }
        "func_train" => {
            let o = ent.origin();
            let (mlo, mhi) = (sub(lo, o), sub(hi, o));
            let c = centre((mlo, mhi));
            let mut stops = Vec::new();
            let mut name = ent.get("target")?.to_string();
            let mut seen = HashSet::new();
            while seen.insert(name.clone()) && stops.len() < 32 {
                let Some(pc) = ents.iter().find(|x| {
                    x.get("targetname") == Some(name.as_str()) && x.class().starts_with("path_")
                }) else {
                    break;
                };
                let at = sub(pc.origin(), c);
                stops.push((add(at, mlo), add(at, mhi)));
                match pc.get("target") {
                    Some(t) => name = t.to_string(),
                    None => break,
                }
            }
            (stops.len() >= 2).then_some(stops)
        }
        "func_tracktrain" => {
            // its origin on each path_track, raised by `height`
            let o = ent.origin();
            let (mlo, mhi) = (sub(lo, o), sub(hi, o));
            let up = ent
                .get("height")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .unwrap_or(0.0);
            let mut stops = Vec::new();
            let mut name = ent.get("target")?.to_string();
            let mut seen = HashSet::new();
            while seen.insert(name.clone()) && stops.len() < 64 {
                let Some(pt) = ents.iter().find(|x| {
                    x.get("targetname") == Some(name.as_str()) && x.class().starts_with("path_")
                }) else {
                    break;
                };
                let at = add(pt.origin(), [0.0, 0.0, up]);
                stops.push((add(at, mlo), add(at, mhi)));
                match pt.get("target") {
                    Some(t) => name = t.to_string(),
                    None => break,
                }
            }
            (stops.len() >= 2).then_some(stops)
        }
        "func_door" => {
            if hi[0] - lo[0] < 64.0 || hi[1] - lo[1] < 64.0 {
                return None;
            }
            let up = match (ent.get("angle"), ent.v3("angles")) {
                (Some("-1"), _) => true,
                (Some("-2"), _) => false,
                (_, Some(a)) if a[0] <= -89.0 => true,
                (_, Some(a)) if a[0] >= 89.0 => false,
                _ => return None,
            };
            let lip = ent
                .get("lip")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .unwrap_or(0.0);
            let d = (hi[2] - lo[2] - lip).max(0.0) * if up { 1.0 } else { -1.0 };
            Some(vec![
                (lo, hi),
                (add(lo, [0.0, 0.0, d]), add(hi, [0.0, 0.0, d])),
            ])
        }
        _ => None,
    }
}

/// Whether `h` is a breakable that holds the user until it is broken: a crate
/// or a grating the user stands on (not one that breaks at the touch,
/// spawnflag 2, or under the weight, 4).
fn crate_at(s: &dyn Space, h: Hit) -> bool {
    matches!(h, Hit::Ent(e) if s.kind_of(e) == Some(Kind::Breakable) && s.ents()[e].flags() & 6 == 0)
}

/// The floors of one column, found top down in the ducked hull, refined to
/// an eighth of a unit: what the user can't pass, and the tops of crates
/// (the user passes those by breaking them, and stands on them till then:
/// c2a3e's way out is over a stack).
fn floors(s: &dyn Space, min: V3, max: V3, cx: i32, cy: i32, out: &mut Vec<Node>) {
    let x = min[0] + (cx as f32 + 0.5) * CELL;
    let y = min[1] + (cy as f32 + 0.5) * CELL;
    let step = 4.0;
    let mut z = max[2] + HALF[3];
    let clear = |h: Hit| open(s, h) && !crate_at(s, h);
    let mut was = s.hit(3, [x, y, z]);
    while z > min[2] - HALF[3] {
        let z2 = z - step;
        let now = s.hit(3, [x, y, z2]);
        // onto something solid (from inside a crate too), or onto a crate
        let solid = open(s, was) && !open(s, now);
        if solid || (clear(was) && !clear(now)) {
            let above = |h: Hit| if solid { open(s, h) } else { clear(h) };
            // the boundary between z (open) and z2 (closed)
            let (mut hi, mut lo) = (z, z2);
            for _ in 0..5 {
                let m = (hi + lo) / 2.0;
                if above(s.hit(3, [x, y, m])) {
                    hi = m;
                } else {
                    lo = m;
                }
            }
            let feet = hi - HALF[3];
            let stand = open(s, s.hit(1, [x, y, feet + HALF[1] + 0.25]));
            let on = match s.hit(3, [x, y, lo]) {
                Hit::Ent(e) => e as u32,
                _ => u32::MAX,
            };
            out.push(Node {
                cx,
                cy,
                feet,
                crouch: !stand,
                on,
            });
        }
        was = now;
        z = z2;
    }
}

// ---- the search ----

/// The cheapest way from `start` to any node `goal` accepts (A*, with the
/// straight distance to `aim` as its guess). `extra(a)` adds to a step's
/// cost (a door not yet opened).
pub fn search(
    s: &dyn Space,
    nav: &Nav,
    start: u32,
    goal: &dyn Fn(u32) -> bool,
    aim: V3,
    extra: &dyn Fn(Act) -> f32,
) -> Option<Vec<(u32, Act)>> {
    #[derive(PartialEq, Eq)]
    struct Q(u32, u32);
    impl Ord for Q {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            o.0.cmp(&self.0).then(o.1.cmp(&self.1))
        }
    }
    impl PartialOrd for Q {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    let n = nav.nodes.len();
    let mut g = vec![f32::INFINITY; n];
    let mut from: Vec<(u32, Act)> = vec![(u32::MAX, Act::Walk); n];
    let mut heap = BinaryHeap::new();
    g[start as usize] = 0.0;
    heap.push(Q(dist(nav.feet(start), aim).to_bits(), start));
    let mut buf = Vec::new();
    let mut seen = 0usize;
    while let Some(Q(_, a)) = heap.pop() {
        if goal(a) {
            let mut path = vec![(a, from[a as usize].1)];
            let mut c = a;
            while from[c as usize].0 != u32::MAX {
                c = from[c as usize].0;
                path.push((c, from[c as usize].1));
            }
            path.reverse();
            path[0].1 = Act::Walk;
            return Some(path);
        }
        seen += 1;
        if seen > 4_000_000 {
            return None;
        }
        nav.moves(s, a, &mut buf);
        for &(b, act, c) in &buf {
            let ng = g[a as usize] + c + extra(act);
            if ng < g[b as usize] {
                g[b as usize] = ng;
                from[b as usize] = (a, act);
                let f = ng + dist(nav.feet(b), aim);
                heap.push(Q(f.to_bits(), b));
            }
        }
    }
    None
}

/// Every node reachable from `start` (for "how near did it get").
fn reach(s: &dyn Space, nav: &Nav, start: u32) -> Vec<bool> {
    let mut seen = vec![false; nav.nodes.len()];
    let mut q = VecDeque::from([start]);
    seen[start as usize] = true;
    let mut buf = Vec::new();
    while let Some(a) = q.pop_front() {
        nav.moves(s, a, &mut buf);
        for &(b, _, _) in &buf {
            if !seen[b as usize] {
                seen[b as usize] = true;
                q.push_back(b);
            }
        }
    }
    seen
}

// ---- what opens what ----

/// What the player does to set a chain going.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opener {
    /// Press use at this entity (a button, a door that opens by use).
    Press(usize),
    /// Walk into this trigger.
    Touch(usize),
    /// Fires by itself (the map's start, a scripted scene): wait.
    Auto,
}

/// Which entities fire which names: `target`, a `multi_manager`'s keys,
/// a monster's `TriggerTarget`.
pub fn firers(ents: &[Ent]) -> HashMap<String, Vec<usize>> {
    let mut m: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, e) in ents.iter().enumerate() {
        for k in ["target", "TriggerTarget", "killtarget"] {
            if let Some(t) = e.get(k)
                && k != "killtarget"
            {
                m.entry(t.to_string()).or_default().push(i);
            }
        }
        // a track's point fires its message as the train passes (c2a3e: the
        // compactor's wall breaks the crate over the hatch, the way out)
        if matches!(e.class(), "path_track" | "path_corner")
            && let Some(t) = e.get("message")
        {
            m.entry(t.to_string()).or_default().push(i);
        }
        // a door fires its `netname` as it shuts (CBaseDoor's close
        // target): c1a1c's lift doors set off the change to c1a2
        if e.class().starts_with("func_door")
            && let Some(t) = e.get("netname")
        {
            m.entry(t.to_string()).or_default().push(i);
        }
        if e.class() == "multi_manager" {
            for (k, _) in &e.pairs {
                if matches!(
                    k.as_str(),
                    "classname" | "targetname" | "origin" | "spawnflags" | "wait"
                ) {
                    continue;
                }
                let name = k.split('#').next().unwrap_or(k);
                m.entry(name.to_string()).or_default().push(i);
            }
        }
    }
    m
}

/// What sets off whatever fires `name`: the nearest player action back
/// through the chain, else `Auto` if the chain starts by itself.
pub fn opener(ents: &[Ent], fire: &HashMap<String, Vec<usize>>, name: &str) -> Option<Opener> {
    let mut q = VecDeque::from([name.to_string()]);
    let mut seen = HashSet::new();
    let mut auto = false;
    let mut depth = 0;
    // a button held by a `master` (a multisource) does nothing until that
    // fires: one without is pressed first (c1a1c's lift has both)
    let mut held: Option<usize> = None;
    while let Some(n) = q.pop_front() {
        if !seen.insert(n.clone()) {
            continue;
        }
        depth += 1;
        if depth > 64 {
            break;
        }
        for &i in fire.get(&n).into_iter().flatten() {
            let e = &ents[i];
            match e.class() {
                "func_button" | "func_rot_button" | "momentary_rot_button" => {
                    if e.get("master").is_none() {
                        return Some(Opener::Press(i));
                    }
                    held.get_or_insert(i);
                }
                "trigger_once" | "trigger_multiple" => return Some(Opener::Touch(i)),
                "func_door" | "func_door_rotating" if e.flags() & 256 != 0 => {
                    return Some(Opener::Press(i));
                }
                "trigger_auto" => auto = true,
                _ => {
                    if let Some(t) = e.get("targetname") {
                        q.push_back(t.to_string());
                    } else if e.class().starts_with("monster_") || e.class() == "scripted_sequence"
                    {
                        auto = true;
                    }
                }
            }
        }
    }
    held.map(Opener::Press).or(auto.then_some(Opener::Auto))
}

/// What a door needs before it opens: nothing (touch), use at it, or the
/// chain that fires it (through its `master` too).
fn door_needs(ents: &[Ent], fire: &HashMap<String, Vec<usize>>, e: usize) -> Option<Opener> {
    let d = &ents[e];
    if let Some(m) = d.get("master") {
        return opener(ents, fire, m).or(Some(Opener::Auto));
    }
    let named = d.get("targetname").filter(|n| fire.contains_key(*n));
    match named {
        Some(n) => opener(ents, fire, n).or(Some(Opener::Auto)),
        None if d.flags() & 256 != 0 => Some(Opener::Press(e)),
        // a named door nothing fires, or an unnamed one: opens on touch
        _ => None,
    }
}

/// What a lift needs before it carries the user: the chain that
/// starts it, when it is named and something fires that name (K13 PC,
/// c1a3a: the lift to c1a3b goes when its button inside is pressed,
/// through a multi_manager; the route rode it with nothing pressed
/// and the bot stood 240 s outside its shut doors). None: it goes by
/// itself or on the weight (a func_plat).
fn lift_needs(ents: &[Ent], fire: &HashMap<String, Vec<usize>>, e: usize) -> Option<Opener> {
    let n = ents[e]
        .get("targetname")
        .filter(|n| fire.contains_key(*n))?;
    opener(ents, fire, n)
}

// ---- a map's route ----

/// One leg: the nodes walked, then what is done at its end.
#[derive(Debug)]
pub struct Leg {
    pub path: Vec<(u32, Act)>,
    pub end: String,
    /// What the leg's end is aimed at (a button's middle, a trigger's,
    /// the level change's): where the bot looks to press use (R737).
    pub aim: V3,
}

/// A map's route, or how far it got.
#[derive(Debug)]
pub struct Route {
    pub legs: Vec<Leg>,
    pub reached: bool,
    pub notes: Vec<String>,
    /// Where the user could get, when the user didn't reach it (for the
    /// picture).
    pub reach: Option<(Vec<bool>, V3, u32)>,
    /// How near the reachable floor came to the goal (units), if it didn't.
    pub short_by: Option<f32>,
    /// Where the feet were carried in from (the last map's route's end), if
    /// the start was chosen by it ([`route_from`]).
    pub came: Option<V3>,
}

/// A target on the way: the nodes that satisfy it, its aim, its words,
/// and the door it opens.
struct Target {
    nodes: HashSet<u32>,
    aim: V3,
    say: String,
    opens: Option<usize>,
}

fn target_for(s: &dyn Space, nav: &Nav, o: Opener) -> Option<Target> {
    let ents = s.ents();
    match o {
        Opener::Press(e) => {
            let c = centre(s.ent_box(e));
            let nodes: HashSet<u32> = nav.near(c, USE_REACH + 36.0).into_iter().collect();
            let nodes: HashSet<u32> = nodes
                .into_iter()
                .filter(|&i| dist(nav.at(i, 1), c) <= USE_REACH + 20.0)
                .collect();
            Some(Target {
                nodes,
                aim: c,
                say: format!(
                    "use {} {}",
                    ents[e].class(),
                    ents[e].get("targetname").unwrap_or("")
                ),
                opens: None,
            })
        }
        Opener::Touch(e) => {
            let b = s.ent_box(e);
            Some(Target {
                nodes: nav.touching(reachable(b)).into_iter().collect(),
                aim: centre(b),
                say: format!(
                    "touch {} {}",
                    ents[e].class(),
                    ents[e].get("targetname").unwrap_or("")
                ),
                opens: None,
            })
        }
        Opener::Auto => None,
    }
}

/// Where a ride that carries the player into the map ends (K13: c0a0e's
/// arrival is in the intro's tram, a func_tracktrain, so the entry box has
/// no floor of the map's own and the map had no route; the bot sat in the
/// stopped tram): the train whose track starts nearest the entry, its
/// path_track chain followed from that start to its last point (no next,
/// or one already seen), and a box round that point tall enough for the
/// train's floor whatever its height key. None without such a train.
fn ride_end(ents: &[Ent], at: V3) -> Option<(V3, V3)> {
    let named = |n: &str| {
        ents.iter()
            .find(|e| e.class() == "path_track" && e.get("targetname") == Some(n))
    };
    let mut best: Option<(f32, &Ent)> = None;
    for t in ents.iter().filter(|e| e.class() == "func_tracktrain") {
        let Some(first) = t.get("target").and_then(named) else {
            continue;
        };
        let o = first.origin();
        let d = (o[0] - at[0]).hypot(o[1] - at[1]).hypot(o[2] - at[2]);
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, first));
        }
    }
    let (_, mut p) = best?;
    let mut seen = HashSet::new();
    while let Some(next) = p.get("target").and_then(named) {
        if !seen.insert(next.get("targetname")?.to_string()) {
            break;
        }
        p = next;
    }
    let o = p.origin();
    Some((
        [o[0] - 96.0, o[1] - 96.0, o[2] - 256.0],
        [o[0] + 96.0, o[1] + 96.0, o[2] + 256.0],
    ))
}

/// A trigger's box grown by what the player reaches without a floor
/// under the user there: a jump up, a dive or a duck down.
fn reachable(b: (V3, V3)) -> (V3, V3) {
    (
        [b.0[0], b.0[1], b.0[2] - 48.0],
        [b.1[0], b.1[1], b.1[2] + JUMP],
    )
}

/// Route a map from `entry` (a point: the landmark's carried position or
/// the player start) to any of `exits` (the changelevel triggers' entity
/// numbers).
#[cfg(test)]
pub fn route(s: &dyn Space, nav: &Nav, entry: (V3, V3), exits: &[usize]) -> Route {
    route_from(s, nav, entry, None, exits)
}

/// [`route`], `came` where the feet will be when the user arrives (the
/// last map's route's end carried by the landmark), when that is known:
/// the start is the place of the entry box nearest it. The HEV suit:
/// `item_suit`, or the `world_items` that is one (type 45, Valve's maps:
/// c1a0d's locker).
fn is_suit(e: &Ent) -> bool {
    e.class() == "item_suit" || (e.class() == "world_items" && e.get("type") == Some("45"))
}

pub fn route_from(
    s: &dyn Space,
    nav: &Nav,
    entry: (V3, V3),
    came: Option<V3>,
    exits: &[usize],
) -> Route {
    let ents = s.ents();
    let fire = firers(ents);
    let mut notes = Vec::new();
    let start = match start_in(s, nav, entry, came).or_else(|| {
        ride_end(s.ents(), centre(entry))
            .and_then(|b| start_in(s, nav, b, None))
            .inspect(|_| {
                notes.push("the entry is a ride's: the route starts where it ends".to_string())
            })
    }) {
        Some(n) => n,
        None => {
            return Route {
                legs: Vec::new(),
                reached: false,
                notes: vec![format!("no floor in the entry box {entry:?}")],
                short_by: None,
                came: None,
                reach: None,
            };
        }
    };
    let mut exit_nodes = HashSet::new();
    let mut aim = [0.0; 3];
    // a changelevel nobody walks into (its box out of reach: c1a1c's lift,
    // a thin box at the roof) that the map fires: the player sets the chain
    // going and waits where the game changes level from, inside the
    // transition volume of its landmark (the engine changes level only with
    // the user in it; with none, anywhere) (K13 PC: c1a1c's route was
    // "reached false", the bot never pressed the lift's button, the change
    // was forced and c1a2 began with the lift's doors shut)
    let mut fired_only = HashSet::new();
    let mut say = "change level";
    for &e in exits {
        let b = s.ent_box(e);
        let touch = nav.touching(reachable(b));
        let fired = ents[e]
            .get("targetname")
            .is_some_and(|n| fire.contains_key(n));
        if touch.is_empty() && fired {
            fired_only.insert(e);
            say = "wait for the level change";
            let lm = ents[e].get("landmark").unwrap_or("");
            let vol = (0..ents.len()).find(|&v| {
                ents[v].class() == "trigger_transition" && ents[v].get("targetname") == Some(lm)
            });
            let room = vol.map_or_else(
                || (sub(b.0, [128.0; 3]), add(b.1, [128.0; 3])),
                |v| s.ent_box(v),
            );
            exit_nodes.extend(nav.touching(room).into_iter().filter(|&i| {
                let f = nav.feet(i);
                (0..3).all(|k| f[k] >= room.0[k] - 1.0 && f[k] <= room.1[k])
            }));
        } else {
            exit_nodes.extend(touch);
        }
        aim = centre(b);
    }
    let mut targets = VecDeque::from([Target {
        nodes: exit_nodes,
        aim,
        say: say.into(),
        opens: None,
    }]);
    // a changelevel that only fires by use (spawnflag 2), or that only the
    // map fires: what fires it
    for &e in exits {
        if ents[e].flags() & 2 != 0 || fired_only.contains(&e) {
            let n = ents[e].get("targetname").unwrap_or("");
            match opener(ents, &fire, n) {
                Some(o @ (Opener::Press(_) | Opener::Touch(_))) => {
                    if let Some(t) = target_for(s, nav, o) {
                        targets.push_front(t);
                    }
                }
                _ => notes.push("the level change is fired by the map itself: wait".into()),
            }
        }
    }
    // the HEV suit, first: the game needs it (Barney opens c1a0d's airlock
    // only to a player wearing it, "!BA_hevno"; without it no HUD, so the
    // X51v would draw and be timed on a different game). A pickup is a
    // touch: the feet within 32 across and a step up or down of where it
    // lies (K13 PC: the taught route ran past c1a0d's suit locker, the
    // airlock stayed shut and the level change was forced)
    for e in ents.iter().filter(|e| is_suit(e)) {
        let o = e.origin();
        let nodes: HashSet<u32> = nav
            .near(o, 48.0)
            .into_iter()
            .filter(|&i| {
                let f = nav.feet(i);
                (f[0] - o[0]).hypot(f[1] - o[1]) <= 32.0 && (f[2] - o[2]).abs() <= 48.0
            })
            .collect();
        if !nodes.is_empty() {
            targets.push_front(Target {
                nodes,
                aim: o,
                say: "touch the HEV suit".into(),
                opens: None,
            });
        }
    }
    let mut opened: HashSet<usize> = HashSet::new();
    let mut asked: HashSet<usize> = HashSet::new();
    let mut legs = Vec::new();
    let mut at = start;
    let mut rounds = 0;
    while let Some(t) = targets.front() {
        rounds += 1;
        if rounds > 64 {
            notes.push("gave up after 64 re-plans".into());
            break;
        }
        let locked = |a: Act| match a {
            Act::Door(d) if !opened.contains(&d) && door_needs(ents, &fire, d).is_some() => 5000.0,
            Act::Lift(e) if !opened.contains(&e) && lift_needs(ents, &fire, e).is_some() => 5000.0,
            _ => 0.0,
        };
        let goal = |n: u32| t.nodes.contains(&n);
        let Some(path) = search(s, nav, at, &goal, t.aim, &locked) else {
            let r = reach(s, nav, at);
            let (short, best) = (0..nav.nodes.len() as u32)
                .filter(|&i| r[i as usize])
                .map(|i| (dist(nav.feet(i), t.aim), i))
                .fold((f32::INFINITY, at), |a, b| if b.0 < a.0 { b } else { a });
            // the moving and breaking parts at the edge of where the
            // user can get, nearest the aim first: what most likely
            // holds the user
            let mut edge: Vec<(f32, String)> = (0..ents.len())
                .filter(|&e| s.kind_of(e).is_some())
                .filter_map(|e| {
                    let (lo, hi) = s.ent_box(e);
                    let grown = (sub(lo, [48.0; 3]), add(hi, [48.0; 3]));
                    nav.touching(grown).iter().any(|&i| r[i as usize]).then(|| {
                        (
                            dist(centre((lo, hi)), t.aim),
                            format!(
                                "{} {}",
                                ents[e].class(),
                                ents[e].get("targetname").unwrap_or("")
                            )
                            .trim()
                            .to_string(),
                        )
                    })
                })
                .collect();
            edge.sort_by(|a, b| a.0.total_cmp(&b.0));
            if !edge.is_empty() {
                let list: Vec<String> = edge.iter().take(4).map(|x| x.1.clone()).collect();
                notes.push(format!("at the edge: {}", list.join(", ")));
            }
            let p = nav.feet(best);
            let q = nav.feet(at);
            notes.push(format!(
                "no way to: {} (aim {:.0} {:.0} {:.0}; from {:.0} {:.0} {:.0}, {} of {} places \
                 reachable, nearest {:.0} {:.0} {:.0})",
                t.say,
                t.aim[0],
                t.aim[1],
                t.aim[2],
                q[0],
                q[1],
                q[2],
                r.iter().filter(|x| **x).count(),
                nav.nodes.len(),
                p[0],
                p[1],
                p[2]
            ));
            // as far as the user can get: the walk to the nearest place,
            // kept as a last leg aimed at the target, so the bot plays the
            // map's reachable part (its monsters, scenes and doors) and a
            // counted assist covers only the gap (R737; 39 of 104 visits
            // were written with no points, the bot standing at the
            // entrance)
            if best != at
                && let Some(path) = search(s, nav, at, &|n| n == best, nav.feet(best), &locked)
            {
                legs.push(Leg {
                    path,
                    end: t.say.clone(),
                    aim: t.aim,
                });
            }
            return Route {
                legs,
                reached: false,
                notes,
                short_by: Some(short),
                came: None,
                reach: Some((r, t.aim, at)),
            };
        };
        // the first locked door on it: its opener goes first
        let mut inserted = false;
        for &(_, act) in &path {
            let (d, needs) = match act {
                Act::Door(d) => (d, door_needs(ents, &fire, d)),
                Act::Lift(e) => (e, lift_needs(ents, &fire, e)),
                _ => continue,
            };
            if opened.contains(&d) {
                continue;
            }
            match needs {
                None => {
                    opened.insert(d);
                }
                Some(Opener::Auto) => {
                    notes.push(format!(
                        "door {} opens by itself or a scene: wait",
                        ents[d].get("targetname").unwrap_or("?")
                    ));
                    opened.insert(d);
                }
                Some(o) => {
                    if !asked.insert(d) {
                        // its opener was planned already and the door is
                        // still in the way: count it open
                        opened.insert(d);
                        continue;
                    }
                    if let Some(mut tt) = target_for(s, nav, o) {
                        tt.opens = Some(d);
                        targets.push_front(tt);
                        inserted = true;
                    } else {
                        opened.insert(d);
                    }
                    break;
                }
            }
        }
        if inserted {
            continue;
        }
        let t = targets.pop_front().unwrap_or_else(|| unreachable!());
        if let Some(d) = t.opens {
            opened.insert(d);
        }
        at = path.last().map_or(at, |p| p.0);
        legs.push(Leg {
            path,
            end: t.say,
            aim: t.aim,
        });
    }
    Route {
        reached: targets.is_empty(),
        legs,
        notes,
        short_by: None,
        came: None,
        reach: None,
    }
}

// ---- the campaign ----

/// A level change out of a map.
#[derive(Clone, Debug)]
pub struct Link {
    pub to: String,
    pub landmark: String,
    pub ent: usize,
    pub bbox: (V3, V3),
    /// Fired by the map (a train, a scene), not walked into: the
    /// player isn't in its box when it fires.
    pub use_only: bool,
}

/// A map's ways out and its landmarks.
#[derive(Clone, Debug, Default)]
pub struct Links {
    pub out: Vec<Link>,
    pub landmarks: HashMap<String, V3>,
    pub starts: Vec<V3>,
    /// Where a scene takes the user from: a teleport the map turns on
    /// itself (it has a `master`), its box and where the user lands.
    pub scenes: Vec<((V3, V3), V3)>,
    /// Where the map's trains stop (`path_corner`).
    pub stops: Vec<V3>,
}

pub fn links(l: &Level) -> Links {
    let mut out = Links::default();
    for (i, e) in l.bsp.ents.iter().enumerate() {
        match e.class() {
            "trigger_changelevel" => {
                if let Some(to) = e.get("map") {
                    out.out.push(Link {
                        to: to.to_ascii_lowercase(),
                        landmark: e.get("landmark").unwrap_or("").to_string(),
                        ent: i,
                        bbox: l.ent_box(i),
                        // fired by name (a train's path, a scene) or only by
                        // use: the player isn't standing in its box; a
                        // box smaller than the player is never stood in
                        use_only: e.flags() & 2 != 0 || e.get("targetname").is_some() || {
                            let (lo, hi) = l.ent_box(i);
                            hi[0] - lo[0] < 32.0 && hi[1] - lo[1] < 32.0
                        },
                    });
                }
            }
            "info_landmark" => {
                // the first of a name, as the game finds it
                // (CChangeLevel:FindLandmark walks the entities in order):
                // c1a1f has two "c1a1b", 98 units apart; the last one kept
                // put c1a1b's route on a ledge 134 over where the user
                // arrives
                if let Some(n) = e.get("targetname") {
                    out.landmarks.entry(n.to_string()).or_insert(e.origin());
                }
            }
            "info_player_start" => out.starts.push(e.origin()),
            "path_corner" => out.stops.push(e.origin()),
            "trigger_teleport" if e.get("master").is_some() => {
                let to = e.get("target").and_then(|t| {
                    let mut all = l.bsp.ents.iter();
                    all.find(|x| x.get("targetname") == Some(t))
                });
                if let Some(to) = to {
                    out.scenes.push((l.ent_box(i), to.origin()));
                }
            }
            _ => {}
        }
    }
    out
}

/// One step of the campaign: route `map` from `from` (none: its start)
/// to `to`.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub map: String,
    pub from: Option<String>,
    pub to: String,
    pub again: bool,
}

/// The campaign walked from `first` through the maps' own level changes,
/// every map entered at least once: the next map not yet seen if one
/// leads on, else back by the fewest changes to a map that still leads
/// to one not yet seen.
pub fn walk(
    first: &str,
    graph: &BTreeMap<String, Links>,
    pick: &mut dyn FnMut(&str, Option<&str>, &str) -> bool,
) -> Vec<Visit> {
    let next_of = |m: &str| -> Vec<String> {
        let mut v: Vec<String> = graph
            .get(m)
            .map(|l| {
                l.out
                    .iter()
                    .map(|k| k.to.clone())
                    .filter(|t| graph.contains_key(t))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v.dedup();
        v
    };
    let mut seen: HashSet<String> = HashSet::from([first.to_string()]);
    let mut out = Vec::new();
    let mut cur = first.to_string();
    let mut prev: Option<String> = None;
    loop {
        // of the maps not yet seen, the first whose exit the route
        // reaches from here (a side map's link is often only usable
        // later), else the first
        let fresh: Vec<String> = next_of(&cur)
            .into_iter()
            .filter(|t| !seen.contains(t))
            .collect();
        let fresh = fresh
            .iter()
            .find(|t| pick(&cur, prev.as_deref(), t))
            .or(fresh.first())
            .cloned();
        let path = match fresh {
            Some(t) => vec![t],
            None => {
                // the fewest changes to a map that leads somewhere new
                let mut q = VecDeque::from([cur.clone()]);
                let mut back: HashMap<String, String> = HashMap::new();
                let mut found = None;
                let mut visited = HashSet::from([cur.clone()]);
                while let Some(m) = q.pop_front() {
                    if m != cur && next_of(&m).iter().any(|t| !seen.contains(t)) {
                        found = Some(m);
                        break;
                    }
                    for t in next_of(&m) {
                        if visited.insert(t.clone()) {
                            back.insert(t.clone(), m.clone());
                            q.push_back(t);
                        }
                    }
                }
                let Some(mut m) = found else { break };
                // going back more than a few maps for a branch is not how
                // the campaign is played: the walk ends, and the maps it
                // never entered are said
                if back_hops(&back, &m, &cur) > MAX_BACK {
                    break;
                }
                let mut p = vec![m.clone()];
                while let Some(b) = back.get(&m) {
                    if *b == cur {
                        break;
                    }
                    p.push(b.clone());
                    m = b.clone();
                }
                p.reverse();
                p
            }
        };
        for t in path {
            let again = out.iter().any(|v: &Visit| v.map == cur);
            out.push(Visit {
                map: cur.clone(),
                from: prev.clone(),
                to: t.clone(),
                again,
            });
            seen.insert(t.clone());
            prev = Some(cur);
            cur = t;
        }
    }
    out
}

/// How far back the walk goes for a branch not yet seen (maps).
const MAX_BACK: usize = 4;

fn back_hops(back: &HashMap<String, String>, m: &str, cur: &str) -> usize {
    let mut n = 0;
    let mut m = m.to_string();
    while let Some(b) = back.get(&m) {
        n += 1;
        if b == cur || n > 64 {
            break;
        }
        m = b.clone();
    }
    n
}

/// Where the player enters `map` coming from `from`: the place in `from`'s
/// level-change trigger, carried across by the landmark both maps share
/// (as the engine carries it); where a scene holds the user there and then
/// takes the user elsewhere (c2a3e: dragged off, dropped in the trash
/// compactor), the place it leaves the user: the play starts there (R816:
/// every assist aimed back at the scene, 5,000 units away).
///
/// Through the level change `from`'s route really leaves by (its
/// landmark): two maps joined twice (c2a5w and c2a5x, by `wtoxa` and
/// `wtoxb`) are entered where the last map was left, never by the first
/// of the two in the file (K13's taping, 2026-12-22: c2a5w's route left
/// by `wtoxb`, c2a5x's was worked from `wtoxa`, 1,400 units off; the
/// bot's put-on there touched the way back and the user did c2a5w three
/// times).
pub fn entry_via(
    graph: &BTreeMap<String, Links>,
    map: &str,
    from: Option<&str>,
    via: Option<&str>,
) -> Option<(V3, V3)> {
    let b = arrival(graph, map, from, via)?;
    let meets = |s: &(V3, V3)| (0..3).all(|k| s.0[k] <= b.1[k] && b.0[k] <= s.1[k]);
    let scene = graph.get(map)?.scenes.iter().find(|s| meets(&s.0));
    Some(scene.map_or(b, |s| around(s.1)))
}

/// Where a point of `from` (the end of its route, the feet) lands in
/// `map` across the level change into it: shifted by the landmark both
/// share, as the engine shifts the user. None where a ride or a scene
/// places the user instead.
pub fn carried(
    graph: &BTreeMap<String, Links>,
    map: &str,
    from: Option<&str>,
    via: Option<&str>,
    q: V3,
) -> Option<V3> {
    let here = graph.get(map)?;
    let there = graph.get(from?)?;
    let link = there
        .out
        .iter()
        .find(|l| l.to == map && via.is_none_or(|v| l.landmark == v))
        .or_else(|| there.out.iter().find(|l| l.to == map))?;
    if link.use_only {
        return None;
    }
    let d = sub(
        *here.landmarks.get(&link.landmark)?,
        *there.landmarks.get(&link.landmark)?,
    );
    Some(add(q, d))
}

/// How far a point is from a box (0 inside).
fn box_dist(b: (V3, V3), q: V3) -> f32 {
    let d: f32 = (0..3)
        .map(|k| (b.0[k] - q[k]).max(q[k] - b.1[k]).max(0.0).powi(2))
        .sum();
    d.sqrt()
}

/// A standing player's box about the origin.
fn around(p: V3) -> (V3, V3) {
    (sub(p, [16.0, 16.0, 40.0]), add(p, [16.0, 16.0, 36.0]))
}

/// [`entry_via`], whatever happens to the user there.
fn arrival(
    graph: &BTreeMap<String, Links>,
    map: &str,
    from: Option<&str>,
    via: Option<&str>,
) -> Option<(V3, V3)> {
    let here = graph.get(map)?;
    let Some(from) = from else {
        return here.starts.first().copied().map(around);
    };
    let there = graph.get(from)?;
    let link = there
        .out
        .iter()
        .find(|l| l.to == map && via.is_none_or(|v| l.landmark == v))
        .or_else(|| there.out.iter().find(|l| l.to == map))?;
    let lm_here = here.landmarks.get(&link.landmark);
    if link.use_only || lm_here.is_none() {
        // the player is wherever the ride left the user: the map's player
        // start nearest the landmark (the maps that are entered by a ride
        // keep one there), else the landmark
        let anchor = lm_here.copied().or(here.starts.first().copied())?;
        let p = here
            .starts
            .iter()
            .copied()
            .min_by(|a, b| dist(*a, anchor).total_cmp(&dist(*b, anchor)))
            .filter(|p| dist(*p, anchor) < 512.0)
            .unwrap_or(anchor);
        return Some(around(p));
    }
    let lm_there = there.landmarks.get(&link.landmark)?;
    let d = sub(*lm_here?, *lm_there);
    // a trigger drawn as a thin wall across a doorway is crossed, not
    // stood in: grown to a player's width each way along its thin side
    let (mut lo, mut hi) = (add(link.bbox.0, d), add(link.bbox.1, d));
    for k in 0..2 {
        if hi[k] - lo[k] < 64.0 {
            let m = (lo[k] + hi[k]) / 2.0;
            lo[k] = m - 32.0;
            hi[k] = m + 32.0;
        }
    }
    // a trigger lying flat across a shaft is ridden through: the play starts
    // at the stop of this map's the ride carries the user to. (R816: c1a4b's
    // route started under its trigger, the bot's put-on there sent the user
    // back to c1a4k, and the user did the shaft over, 79 assists.)
    if hi[2] - lo[2] < 32.0 && (0..2).all(|k| hi[k] - lo[k] > 128.0) {
        let mid = centre((lo, hi));
        let over = |p: &&V3| {
            (0..2).all(|k| lo[k] <= p[k] && p[k] <= hi[k]) && (p[2] - mid[2]).abs() > 64.0
        };
        let near = |p: &&V3| (p[2] - mid[2]).abs();
        let stop = here.stops.iter().filter(over);
        if let Some(p) = stop.min_by(|a, b| near(a).total_cmp(&near(b))) {
            return Some(around(*p));
        }
    }
    Some((lo, hi))
}

/// Where in the entry box the player stands: the floor with the most
/// room inside it (a trigger's box is drawn round the place the player
/// stands, and may reach a roof or the floor below), its place nearest
/// the box's middle. His standing hull, 72 high, touches the box from a
/// floor up to 72 under it.
///
/// `came`: where the feet will be, when the last map's route is known
/// (its end carried by the landmark, as the engine carries the user):
/// the place of the box nearest that, whatever floor has the most room
/// (K13: c2a1b's route left by the floor under the vent its trigger also
/// holds; c2a1a's route was worked from the vent, the floor that reaches
/// furthest, and the bot arrived under it, 82 units down, put on three
/// times).
fn start_in(s: &dyn Space, nav: &Nav, b: (V3, V3), came: Option<V3>) -> Option<u32> {
    let c = centre(b);
    let reach_box = ([b.0[0], b.0[1], b.0[2] - 72.0], b.1);
    let inside: Vec<u32> = nav
        .touching(reach_box)
        .into_iter()
        .filter(|&i| {
            let f = nav.nodes[i as usize].feet;
            f >= b.0[2] - 72.0 && f <= b.1[2]
        })
        .collect();
    if let Some(q) = came {
        let d = |i: u32| {
            let f = nav.feet(i);
            (f[0] - q[0]).hypot(f[1] - q[1]).hypot((f[2] - q[2]) * 2.0)
        };
        if let Some(i) = inside
            .iter()
            .copied()
            .min_by(|&a, &b| d(a).total_cmp(&d(b)))
        {
            return Some(i);
        }
    }
    let mut by_floor: BTreeMap<i32, Vec<u32>> = BTreeMap::new();
    for &i in &inside {
        by_floor
            .entry((nav.nodes[i as usize].feet / 8.0).round() as i32)
            .or_default()
            .push(i);
    }
    // each floor's place nearest the middle; of those, the one the user
    // can get furthest from (a box drawn round a doorway also holds the
    // tops of its walls, where nobody stands: those reach almost nothing)
    let mids: Vec<u32> = by_floor
        .values()
        .filter_map(|v| {
            v.iter().copied().min_by(|&a, &b| {
                let (pa, pb) = (nav.feet(a), nav.feet(b));
                let da = (pa[0] - c[0]).hypot(pa[1] - c[1]);
                let db = (pb[0] - c[0]).hypot(pb[1] - c[1]);
                da.total_cmp(&db)
            })
        })
        .collect();
    let best = if mids.len() > 1 {
        mids.iter()
            .copied()
            .max_by_key(|&m| reach(s, nav, m).iter().filter(|x| **x).count())
    } else {
        mids.first().copied()
    };
    match best {
        Some(v) => Some(v),
        // no floor in the box (a ride's car is somewhere else when the
        // map starts): the nearest floor to it
        None => nav.near(c, 384.0).first().copied(),
    }
}

/// Whether a map is the single-player campaign's (`c0a0` to `c5a1`).
pub fn is_campaign(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() >= 4 && b[0] == b'c' && b[1].is_ascii_digit() && b[2] == b'a' && b[3].is_ascii_digit()
}

/// Where a visit's route leads, as written: `(end)` on the campaign's
/// last map, where the game ends and its one changelevel only goes back
/// (the bot read `c5a1 ... to c4a3` and its skip ahead went back, six
/// hours round the two maps, 2026-12-15).
fn leaves_to<'a>(map: &str, v: &'a Visit) -> &'a str {
    if map.eq_ignore_ascii_case(crate::campaign::last_map()) {
        "(end)"
    } else {
        &v.to
    }
}

/// A route as text: the legs' turning points and what is done at each.
pub fn route_text(map: &str, v: &Visit, nav: &Nav, ents: &[Ent], r: &Route) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "map {map} from {} to {}{}",
        v.from.as_deref().unwrap_or("(start)"),
        leaves_to(map, v),
        if v.again { " (again)" } else { "" }
    );
    let _ = writeln!(s, "reached {}", r.reached);
    for n in &r.notes {
        let _ = writeln!(s, "note {n}");
    }
    for leg in &r.legs {
        let mut last: Option<Act> = None;
        for (i, &(n, act)) in leg.path.iter().enumerate() {
            let keep = i == 0 || i + 1 == leg.path.len() || Some(act) != last || act != Act::Walk;
            last = Some(act);
            if !keep {
                continue;
            }
            let p = nav.feet(n);
            let what = match act {
                Act::Walk => "walk".to_string(),
                Act::Crouch => "crouch".into(),
                Act::Jump => "jump".into(),
                Act::Drop => "drop".into(),
                Act::Climb => "climb".into(),
                Act::Swim => "swim".into(),
                Act::Lift(e) => format!("lift {}", ents[e].get("targetname").unwrap_or("")),
                Act::Door(e) => format!("door {}", ents[e].get("targetname").unwrap_or("")),
                Act::Break(e) => format!("break {}", ents[e].get("targetname").unwrap_or("")),
            };
            let _ = writeln!(s, "  {:.0} {:.0} {:.0} {what}", p[0], p[1], p[2]);
        }
        let _ = writeln!(
            s,
            "  then {} at {:.0} {:.0} {:.0}",
            leg.end, leg.aim[0], leg.aim[1], leg.aim[2]
        );
    }
    s
}

/// The route as the campaign bot reads it (R737, `rpbot.txt`;
/// ports/xash/platform/bot_rp.c): the same lines as [`route_text`], but
/// every place a player must pass kept: each corner of a walk (a turn of
/// more than 12 degrees from the last kept place, or 192 units on), the
/// takeoff before every jump, climb or other move, and each move's own
/// places, so walking point to point in straight lines stays on the
/// floors the route found.
pub fn bot_text(map: &str, v: &Visit, nav: &Nav, ents: &[Ent], r: &Route) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "map {map} from {} to {}",
        v.from.as_deref().unwrap_or("(start)"),
        leaves_to(map, v)
    );
    let _ = writeln!(s, "reached {}", r.reached);
    for leg in &r.legs {
        let path = &leg.path;
        let mut kept: Option<V3> = None;
        for (i, &(n, act)) in path.iter().enumerate() {
            let p = nav.feet(n);
            let next = path.get(i + 1);
            let mut keep = i == 0 || next.is_none() || act != Act::Walk;
            if let Some(&(m, a)) = next {
                keep |= a != Act::Walk;
                if let Some(k) = kept
                    && !keep
                {
                    let q = nav.feet(m);
                    let (ax, ay) = (p[0] - k[0], p[1] - k[1]);
                    let (bx, by) = (q[0] - p[0], q[1] - p[1]);
                    let (la, lb) = (ax.hypot(ay), bx.hypot(by));
                    if la > 192.0 {
                        keep = true;
                    } else if la > 1.0 && lb > 1.0 {
                        let cos = (ax * bx + ay * by) / (la * lb);
                        keep = cos < 12f32.to_radians().cos() || (q[2] - p[2]).abs() > 18.0;
                    }
                }
            }
            if !keep {
                continue;
            }
            kept = Some(p);
            let what = match act {
                Act::Walk => "walk".to_string(),
                Act::Crouch => "crouch".into(),
                Act::Jump => "jump".into(),
                Act::Drop => "drop".into(),
                Act::Climb => "climb".into(),
                Act::Swim => "swim".into(),
                Act::Lift(e) => format!("lift {}", ents[e].get("targetname").unwrap_or("")),
                Act::Door(e) => format!("door {}", ents[e].get("targetname").unwrap_or("")),
                Act::Break(e) => format!("break {}", ents[e].get("targetname").unwrap_or("")),
            };
            let _ = writeln!(s, "  {:.0} {:.0} {:.0} {what}", p[0], p[1], p[2]);
        }
        let _ = writeln!(
            s,
            "  then {} at {:.0} {:.0} {:.0}",
            leg.end, leg.aim[0], leg.aim[1], leg.aim[2]
        );
    }
    s
}

/// What stands between where the user got and the floors beside it the
/// user couldn't reach: for each such neighbouring pair within a jump's
/// height, what the move met (the wall, an entity by class and name, or
/// "too high"), counted, with one place each.
fn why(s: &dyn Space, nav: &Nav, reach: &[bool]) -> Vec<(usize, String, V3)> {
    let mut count: BTreeMap<String, (usize, V3)> = BTreeMap::new();
    for (i, n) in nav.nodes.iter().enumerate() {
        if !reach[i] {
            continue;
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            for &b in nav.cols.get(&(n.cx + dx, n.cy + dy)).into_iter().flatten() {
                if reach[b as usize] {
                    continue;
                }
                let nb = nav.nodes[b as usize];
                let d = nb.feet - n.feet;
                if d.abs() > 200.0 {
                    continue;
                }
                let key = if d > JUMP {
                    "too high".to_string()
                } else {
                    let hull = if n.crouch || nb.crouch { 3 } else { 1 };
                    let (pa, pb) = (nav.at(i as u32, hull), nav.at(b, hull));
                    let z = pa[2].max(pb[2]) + 1.0;
                    let mid = [(pa[0] + pb[0]) / 2.0, (pa[1] + pb[1]) / 2.0, z];
                    match [mid, [pb[0], pb[1], z]]
                        .iter()
                        .map(|&p| s.hit(hull, p))
                        .find(|h| !open(s, *h))
                    {
                        Some(Hit::Solid) => "wall".to_string(),
                        Some(Hit::Ent(e)) => format!(
                            "{} {}",
                            s.ents()[e].class(),
                            s.ents()[e].get("targetname").unwrap_or("")
                        ),
                        _ => format!("open, {:+.0} high", d),
                    }
                };
                let e = count.entry(key).or_insert((0, nav.feet(i as u32)));
                e.0 += 1;
            }
        }
    }
    let mut v: Vec<(usize, String, V3)> = count.into_iter().map(|(k, (n, p))| (n, k, p)).collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v
}

/// A failed route seen from above, a pixel a grid cell, twice size: grey
/// where the user can stand but couldn't get, green where the user could
/// (brighter higher), blue where the user started, red the aim.
fn picture(nav: &Nav, reach: &[bool], aim: V3, from: u32) -> Vec<u8> {
    let (mut x1, mut y1) = (1, 1);
    let (mut z0, mut z1) = (f32::INFINITY, f32::NEG_INFINITY);
    for n in &nav.nodes {
        x1 = x1.max(n.cx + 1);
        y1 = y1.max(n.cy + 1);
        z0 = z0.min(n.feet);
        z1 = z1.max(n.feet);
    }
    let (w, h) = (x1 as usize * 2, y1 as usize * 2);
    let mut rgb = vec![16u8; w * h * 3];
    let mut put = |cx: i32, cy: i32, c: [u8; 3]| {
        for dy in 0..2 {
            for dx in 0..2 {
                let (x, y) = (cx as usize * 2 + dx, (y1 - 1 - cy) as usize * 2 + dy);
                if x < w && y < h {
                    rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&c);
                }
            }
        }
    };
    let mut order: Vec<usize> = (0..nav.nodes.len()).collect();
    order.sort_by_key(|&i| reach[i]);
    for i in order {
        let n = nav.nodes[i];
        let t = ((n.feet - z0) / (z1 - z0).max(1.0) * 160.0) as u8;
        put(
            n.cx,
            n.cy,
            if reach[i] {
                [0, 80 + t, 40]
            } else {
                [50 + t / 3, 50 + t / 3, 50 + t / 3]
            },
        );
    }
    let cell = |p: V3| {
        (
            ((p[0] - nav.min[0]) / CELL).floor() as i32,
            ((p[1] - nav.min[1]) / CELL).floor() as i32,
        )
    };
    let f = nav.nodes[from as usize];
    let a = cell(aim);
    for d in -3..=3 {
        for e in -3..=3 {
            put(f.cx + d, f.cy + e, [60, 120, 255]);
            put(a.0 + d, a.1 + e, [255, 40, 40]);
        }
    }
    crate::ui_preview::png_rgb(w as u32, h as u32, &rgb)
}

/// One map's top-down picture with the bot's walk drawn on it (K13,
/// 2026-12-23): the floors the user can stand on grey (brighter higher),
/// the places joined in white, the start green, the last place blue, each
/// put-on a red cross. A pixel a 2x2 grid cell, as [`picture`].
///
/// # Errors
/// The map's file can't be read or parsed.
pub fn walk_picture(
    valve: &Path,
    map: &str,
    walk: &[V3],
    put_ons: &[V3],
) -> Result<Vec<u8>, String> {
    let p = valve.join("maps").join(format!("{map}.bsp"));
    let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let bsp = Bsp::parse(&b).map_err(|e| format!("{map}: {e}"))?;
    let nav = Nav::build(&Level::new(bsp));
    let (mut x1, mut y1) = (1, 1);
    let (mut z0, mut z1) = (f32::INFINITY, f32::NEG_INFINITY);
    for n in &nav.nodes {
        x1 = x1.max(n.cx + 1);
        y1 = y1.max(n.cy + 1);
        z0 = z0.min(n.feet);
        z1 = z1.max(n.feet);
    }
    let (w, h) = (x1 as usize * 2, y1 as usize * 2);
    let mut rgb = vec![16u8; w * h * 3];
    let mut put = |cx: i32, cy: i32, c: [u8; 3]| {
        if cx < 0 || cy < 0 || cx >= x1 || cy >= y1 {
            return;
        }
        for dy in 0..2 {
            for dx in 0..2 {
                let (x, y) = (cx as usize * 2 + dx, (y1 - 1 - cy) as usize * 2 + dy);
                rgb[(y * w + x) * 3..(y * w + x) * 3 + 3].copy_from_slice(&c);
            }
        }
    };
    for n in &nav.nodes {
        let t = ((n.feet - z0) / (z1 - z0).max(1.0) * 140.0) as u8;
        put(n.cx, n.cy, [40 + t / 2, 40 + t / 2, 40 + t / 2]);
    }
    let cell = |p: V3| {
        (
            ((p[0] - nav.min[0]) / CELL).floor() as i32,
            ((p[1] - nav.min[1]) / CELL).floor() as i32,
        )
    };
    for pair in walk.windows(2) {
        let (a, b) = (cell(pair[0]), cell(pair[1]));
        let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).max(1);
        for k in 0..=steps {
            put(
                a.0 + (b.0 - a.0) * k / steps,
                a.1 + (b.1 - a.1) * k / steps,
                [255, 255, 255],
            );
        }
    }
    let mut mark = |p: V3, c: [u8; 3], cross: bool| {
        let (x, y) = cell(p);
        for d in -4..=4 {
            if cross {
                put(x + d, y + d, c);
                put(x + d, y - d, c);
            } else {
                for e in -3..=3 {
                    put(x + d.clamp(-3, 3), y + e, c);
                }
            }
        }
    };
    if let (Some(&a), Some(&z)) = (walk.first(), walk.last()) {
        mark(a, [40, 220, 60], false);
        mark(z, [60, 120, 255], false);
    }
    for &p in put_ons {
        mark(p, [255, 40, 40], true);
    }
    Ok(crate::ui_preview::png_rgb(w as u32, h as u32, &rgb))
}

/// `cargo xtask hl-route`: every campaign map routed, the routes in
/// `target/hl-route`, the summary in `docs/reports/hl-campaign/routes.md`.
pub fn run(root: &Path, valve: &Path, only: &[String]) -> Result<String, String> {
    let maps_dir = valve.join("maps");
    let mut names: Vec<String> = std::fs::read_dir(&maps_dir)
        .map_err(|e| format!("{}: {e}", maps_dir.display()))?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            n.strip_suffix(".bsp").map(str::to_string)
        })
        .filter(|n| is_campaign(n))
        .collect();
    names.sort();
    let mut levels: BTreeMap<String, Level> = BTreeMap::new();
    let mut graph: BTreeMap<String, Links> = BTreeMap::new();
    for n in &names {
        let p = maps_dir.join(format!("{n}.bsp"));
        let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let bsp = Bsp::parse(&b).map_err(|e| format!("{n}: {e}"))?;
        let l = Level::new(bsp);
        graph.insert(n.clone(), links(&l));
        levels.insert(n.clone(), l);
    }
    // the chapter the long jump module is picked up in (c3a2d's c3): every
    // later chapter's gaps are long jumps (K13: Xen's c4a1b, c4a1c and
    // c4a1f reached 196 to 280 places of hundreds of thousands, islands a
    // plain jump doesn't cross)
    let lj_chapter: Option<String> = levels
        .iter()
        .filter(|(n, _)| n.starts_with('c'))
        .find(|(_, l)| l.bsp.ents.iter().any(|e| e.class() == "item_longjump"))
        .and_then(|(n, _)| n.get(..2).map(str::to_string));
    let mut navs: HashMap<String, Nav> = HashMap::new();
    let mut built_in: HashMap<String, f32> = HashMap::new();
    // a visit's route by its map, where from, where to and the landmark
    // it was entered by (none: the first way in)
    type Key = (String, Option<String>, String, Option<String>);
    let mut routes: HashMap<Key, (Route, Option<String>, Option<V3>)> = HashMap::new();
    // the route, the landmark of the level change it leaves by and the
    // feet at its end; `came` the last visit's end, carried here
    let mut solve =
        |map: &str, from: Option<&str>, to: &str, via: Option<&str>, came: Option<V3>| {
            let key = (
                map.to_string(),
                from.map(str::to_string),
                to.to_string(),
                via.map(str::to_string),
            );
            if let Some((r, by, end)) = routes.get(&key)
                && (came.is_none() || r.came == came)
            {
                return (r.reached, by.clone(), *end);
            }
            let l = &levels[map];
            let t0 = std::time::Instant::now();
            let nav = navs.entry(map.to_string()).or_insert_with(|| Nav::build(l));
            nav.long_jump = lj_chapter
                .as_deref()
                .is_some_and(|c| map.get(..2).is_some_and(|m| m > c));
            built_in
                .entry(map.to_string())
                .or_insert(t0.elapsed().as_secs_f32());
            let exits: Vec<usize> = graph[map]
                .out
                .iter()
                .filter(|x| x.to == to)
                .map(|x| x.ent)
                .collect();
            let came = came.filter(|_| {
                // a scene or a ride places the user elsewhere than the carry
                entry_via(&graph, map, from, via) == arrival(&graph, map, from, via)
            });
            let r = match entry_via(&graph, map, from, via) {
                Some(p) => {
                    let mut r = route_from(l, nav, p, came, &exits);
                    r.came = came;
                    r
                }
                None => Route {
                    legs: Vec::new(),
                    reached: false,
                    notes: vec!["no entry point (no shared landmark)".into()],
                    short_by: None,
                    came: None,
                    reach: None,
                },
            };
            // the way out the last point stands at (the nearest of those to `to`)
            let last = r
                .legs
                .last()
                .and_then(|g| g.path.last())
                .map(|p| nav.feet(p.0));
            let by = last.filter(|_| r.reached).and_then(|q| {
                graph[map]
                    .out
                    .iter()
                    .filter(|x| x.to == to)
                    .min_by(|a, b| box_dist(a.bbox, q).total_cmp(&box_dist(b.bbox, q)))
                    .map(|x| x.landmark.clone())
            });
            let ok = r.reached;
            let end = last.filter(|_| ok);
            routes.insert(key, (r, by.clone(), end));
            (ok, by, end)
        };
    // RP_ROUTE_PROBE="map x y": what each hull meets down that column
    if let Some(pr) = std::env::var_os("RP_ROUTE_PROBE") {
        let pr = pr.to_string_lossy().to_string();
        let w: Vec<&str> = pr.split_whitespace().collect();
        if let (Some(l), Some(x), Some(y)) = (
            w.first().and_then(|m| levels.get(*m)),
            w.get(1).and_then(|v| v.parse::<f32>().ok()),
            w.get(2).and_then(|v| v.parse::<f32>().ok()),
        ) {
            let (min, max) = l.bounds();
            let mut last = (None, None);
            let mut z = max[2];
            while z > min[2] {
                let h = (l.hit(1, [x, y, z]), l.hit(3, [x, y, z]));
                if (Some(h.0), Some(h.1)) != last {
                    eprintln!("      z {z:6.0}: hull 1 {:?}, hull 3 {:?}", h.0, h.1);
                    last = (Some(h.0), Some(h.1));
                }
                z -= 2.0;
            }
        }
        // a probe only looks: the routes and their files are left as they
        // are (K13: a probe of one map rewrote rpbot.txt with that map
        // alone, and the next run would have copied it to the card)
        return Ok(String::new());
    }
    let visits = if only.is_empty() {
        let mut v = walk("c0a0", &graph, &mut |m, f, t| solve(m, f, t, None, None).0);
        // a map the walk never entered (its way in was a route that
        // failed, and going back for it was too far) still gets its own
        // visit: from each map that leads in, to each way out, the first
        // that reaches its exit (the bot starts it from a save)
        let entered: HashSet<String> = v.iter().map(|x| x.map.clone()).collect();
        for m in names.iter().filter(|m| !entered.contains(*m)) {
            let froms: Vec<String> = graph
                .iter()
                .filter(|(_, l)| l.out.iter().any(|k| &k.to == m))
                .map(|(n, _)| n.clone())
                .collect();
            let mut tos: Vec<String> = graph[m]
                .out
                .iter()
                .map(|k| k.to.clone())
                .filter(|t| graph.contains_key(t))
                .collect();
            tos.sort();
            tos.dedup();
            let mut pairs = Vec::new();
            for f in &froms {
                for t in &tos {
                    if t != f || tos.len() == 1 {
                        pairs.push((f.clone(), t.clone()));
                    }
                }
            }
            let pick = pairs
                .iter()
                .find(|(f, t)| solve(m, Some(f), t, None, None).0)
                .or(pairs.first())
                .cloned();
            if let Some((f, t)) = pick {
                v.push(Visit {
                    map: m.clone(),
                    from: Some(f),
                    to: t,
                    again: false,
                });
            }
        }
        v
    } else {
        walk("c0a0", &graph, &mut |_, _, _| true)
            .into_iter()
            .filter(|v| only.contains(&v.map))
            .collect()
    };
    // each visit entered where the one before it left (R816, K13)
    let mut vias: Vec<Option<String>> = Vec::new();
    let mut left: Option<String> = None;
    let mut end: Option<V3> = None;
    for (k, v) in visits.iter().enumerate() {
        let chained = k > 0 && {
            let p = &visits[k - 1];
            v.from.as_deref() == Some(p.map.as_str()) && p.to == v.map
        };
        let via = if chained { left.clone() } else { None };
        let came = end
            .filter(|_| chained)
            .and_then(|q| carried(&graph, &v.map, v.from.as_deref(), via.as_deref(), q));
        (_, left, end) = solve(&v.map, v.from.as_deref(), &v.to, via.as_deref(), came);
        vias.push(via);
    }
    let out_dir = root.join("target").join("hl-route");
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    // the last run's routes and pictures go: a map whose visits changed
    // must not leave old files beside the new
    for f in std::fs::read_dir(&out_dir).into_iter().flatten().flatten() {
        let p = f.path();
        if matches!(
            p.extension().and_then(|e| e.to_str()),
            Some("route" | "png")
        ) {
            let _ = std::fs::remove_file(p);
        }
    }
    let mut rows = Vec::new();
    let mut bot = String::new();
    for (k, v) in visits.iter().enumerate() {
        let l = &levels[&v.map];
        let nav = &navs[&v.map];
        let built = built_in.get(&v.map).copied().unwrap_or(0.0);
        let r = &routes[&(v.map.clone(), v.from.clone(), v.to.clone(), vias[k].clone())].0;
        let text = route_text(&v.map, v, nav, &l.bsp.ents, r);
        bot.push_str(&bot_text(&v.map, v, nav, &l.bsp.ents, r));
        if let Some((reach, aim, from)) = &r.reach {
            let png = picture(nav, reach, *aim, *from);
            if std::env::var_os("RP_ROUTE_WHY").is_some() {
                for (n, k, p) in why(l, nav, reach).into_iter().take(8) {
                    eprintln!("      {n:5} {k} (e.g. {:.0} {:.0} {:.0})", p[0], p[1], p[2]);
                }
            }
            let f = out_dir.join(format!("{k:03}-{}-to-{}.png", v.map, v.to));
            std::fs::write(&f, png).map_err(|e| format!("{}: {e}", f.display()))?;
        }
        let f = out_dir.join(format!("{k:03}-{}-to-{}.route", v.map, v.to));
        std::fs::write(&f, text).map_err(|e| format!("{}: {e}", f.display()))?;
        let mut acts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut len = 0.0f32;
        for leg in &r.legs {
            for w in leg.path.windows(2) {
                len += dist(nav.feet(w[0].0), nav.feet(w[1].0));
                let a = match w[1].1 {
                    Act::Walk => continue,
                    Act::Crouch => "crouch",
                    Act::Jump => "jump",
                    Act::Drop => "drop",
                    Act::Climb => "climb",
                    Act::Lift(_) => "lift",
                    Act::Swim => "swim",
                    Act::Door(_) => "door",
                    Act::Break(_) => "break",
                };
                *acts.entry(a).or_default() += 1;
            }
        }
        let uses = r.legs.len().saturating_sub(1);
        eprintln!(
            "    {:>3} {:7} -> {:7} {} ({} places, {:.1} s)",
            k,
            v.map,
            v.to,
            if r.reached { "reached" } else { "NOT reached" },
            nav.nodes.len(),
            built
        );
        rows.push((
            v.clone(),
            r.reached,
            len,
            uses,
            acts,
            r.short_by,
            r.notes.clone(),
        ));
    }
    // every visit's route in one file, as the campaign bot reads it from
    // the game's folder (R737)
    let f = out_dir.join("rpbot.txt");
    std::fs::write(&f, bot).map_err(|e| format!("{}: {e}", f.display()))?;
    let reached = rows.iter().filter(|r| r.1).count();
    let mut md = String::new();
    let _ = writeln!(md, "# Half-Life campaign routes (`cargo xtask hl-route`)\n");
    let _ = writeln!(
        md,
        "The campaign bot's routes (R737, the roadmap's 7h7; design/hl-campaign-test.md \
         \"The campaign bot\"), worked out from the owner's own maps: each map's \
         collision hulls and its trigger chains. Generated; the routes themselves \
         stay in `target/hl-route` (worked from Valve's maps).\n"
    );
    let _ = writeln!(
        md,
        "**{reached} of {} visits reach their exit** ({} campaign maps, walked from c0a0 \
         through their own level changes).\n",
        rows.len(),
        names.len()
    );
    let entered: HashSet<&str> = rows.iter().map(|r| r.0.map.as_str()).collect();
    let never: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| !entered.contains(n))
        .collect();
    let with_route: HashSet<&str> = rows
        .iter()
        .filter(|r| r.1)
        .map(|r| r.0.map.as_str())
        .collect();
    let _ = writeln!(
        md,
        "**{} of {} campaign maps have a route** (a visit that reaches its exit). Never \
         entered by the walk: {}.\n",
        with_route.len(),
        names.len(),
        if never.is_empty() {
            "none".to_string()
        } else {
            never.join(", ")
        }
    );
    let _ = writeln!(
        md,
        "| # | Map | From | To | Reached | Length | Uses | Moves | Notes |"
    );
    let _ = writeln!(md, "|---|---|---|---|---|---|---|---|---|");
    for (k, (v, ok, len, uses, acts, short, notes)) in rows.iter().enumerate() {
        let moves: Vec<String> = acts.iter().map(|(a, n)| format!("{a} {n}")).collect();
        let mut nt = notes.join("; ");
        if let Some(s) = short {
            let _ = write!(nt, "; nearest {s:.0} units");
        }
        let _ = writeln!(
            md,
            "| {k} | {} | {} | {} | {} | {:.0} | {uses} | {} | {} |",
            v.map,
            v.from.as_deref().unwrap_or("start"),
            v.to,
            if *ok { "yes" } else { "**no**" },
            len,
            moves.join(", "),
            nt.trim_start_matches("; ").replace('|', "/")
        );
    }
    Ok(md)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test level made of boxes: solid boxes, entity boxes, liquid
    /// boxes, inside one big empty room.
    struct Boxes {
        room: (V3, V3),
        solid: Vec<(V3, V3)>,
        liquid: Vec<(V3, V3)>,
        parts: Vec<(usize, Kind, V3, V3)>,
        ents: Vec<Ent>,
    }

    fn inside(p: V3, b: &(V3, V3), hull: usize) -> bool {
        let (w, h) = (WIDE[hull], HALF[hull]);
        p[0] > b.0[0] - w
            && p[0] < b.1[0] + w
            && p[1] > b.0[1] - w
            && p[1] < b.1[1] + w
            && p[2] > b.0[2] - h
            && p[2] < b.1[2] + h
    }

    impl Space for Boxes {
        fn bounds(&self) -> (V3, V3) {
            self.room
        }
        fn hit(&self, hull: usize, p: V3) -> Hit {
            let (w, h) = (WIDE[hull], HALF[hull]);
            let r = self.room;
            if p[0] < r.0[0] + w
                || p[0] > r.1[0] - w
                || p[1] < r.0[1] + w
                || p[1] > r.1[1] - w
                || p[2] < r.0[2] + h
                || p[2] > r.1[2] - h
            {
                return Hit::Solid;
            }
            if self.solid.iter().any(|b| inside(p, b, hull)) {
                return Hit::Solid;
            }
            for &(e, _, lo, hi) in &self.parts {
                if inside(p, &(lo, hi), hull) {
                    return Hit::Ent(e);
                }
            }
            if self.liquid.iter().any(|b| {
                p[0] > b.0[0]
                    && p[0] < b.1[0]
                    && p[1] > b.0[1]
                    && p[1] < b.1[1]
                    && p[2] > b.0[2]
                    && p[2] < b.1[2]
            }) {
                return Hit::Liquid;
            }
            Hit::Empty
        }
        fn ents(&self) -> &[Ent] {
            &self.ents
        }
        fn ent_box(&self, e: usize) -> (V3, V3) {
            if let Some(p) = self.parts.iter().find(|p| p.0 == e) {
                return (p.2, p.3);
            }
            if let Some(b) = self.ents[e].v3("mins").zip(self.ents[e].v3("maxs")) {
                return b;
            }
            (self.ents[e].origin(), self.ents[e].origin())
        }
        fn kind_of(&self, e: usize) -> Option<Kind> {
            self.parts.iter().find(|p| p.0 == e).map(|p| p.1)
        }
    }

    fn ent(pairs: &[(&str, &str)]) -> Ent {
        Ent {
            pairs: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    /// The intro's tram: the ride's end is its track's last point, found
    /// from the train whose track starts nearest the entry; a looping
    /// track stops at the point that comes round again.
    #[test]
    fn ride_end_follows_the_nearest_trains_track() {
        let ents = vec![
            ent(&[("classname", "func_tracktrain"), ("target", "a1")]),
            ent(&[
                ("classname", "path_track"),
                ("targetname", "a1"),
                ("origin", "0 0 0"),
                ("target", "a2"),
            ]),
            ent(&[
                ("classname", "path_track"),
                ("targetname", "a2"),
                ("origin", "500 0 -100"),
                ("target", "a3"),
            ]),
            ent(&[
                ("classname", "path_track"),
                ("targetname", "a3"),
                ("origin", "900 0 -200"),
            ]),
            ent(&[("classname", "func_tracktrain"), ("target", "b1")]),
            ent(&[
                ("classname", "path_track"),
                ("targetname", "b1"),
                ("origin", "5000 0 0"),
                ("target", "b2"),
            ]),
            ent(&[
                ("classname", "path_track"),
                ("targetname", "b2"),
                ("origin", "6000 0 0"),
                ("target", "b1"),
            ]),
        ];
        let (lo, hi) = ride_end(&ents, [10.0, 0.0, 40.0]).unwrap();
        assert_eq!(centre((lo, hi)), [900.0, 0.0, -200.0]);
        let (lo, hi) = ride_end(&ents, [5100.0, 0.0, 40.0]).unwrap();
        assert_eq!(centre((lo, hi)), [5000.0, 0.0, 0.0]);
        assert!(ride_end(&ents[1..4], [0.0; 3]).is_none());
    }

    /// A room 1024 x 512, floor at 0, ceiling 256, a wall across x = 480..544
    /// with a gap at y 384..512 (or none), an exit trigger on the far side.
    fn room(gap: bool) -> Boxes {
        let mut solid = vec![(
            [480.0, 0.0, 0.0],
            [544.0, if gap { 384.0 } else { 512.0 }, 256.0],
        )];
        // the floor slab (the room's own bottom is at -64)
        solid.push(([0.0, 0.0, -64.0], [1024.0, 512.0, 0.0]));
        Boxes {
            room: ([0.0, 0.0, -64.0], [1024.0, 512.0, 256.0]),
            solid,
            liquid: Vec::new(),
            parts: Vec::new(),
            ents: vec![
                ent(&[("classname", "worldspawn")]),
                ent(&[
                    ("classname", "trigger_changelevel"),
                    ("map", "next"),
                    ("mins", "900 0 0"),
                    ("maxs", "1024 512 128"),
                ]),
            ],
        }
    }

    #[test]
    fn the_campaign_s_last_map_leads_to_the_end_never_back() {
        // its one changelevel is the landmark back to c4a3: written so, the
        // bot's skip ahead went back (six hours round the two, 2026-12-15)
        let v = |map: &str, to: &str| Visit {
            map: map.into(),
            from: Some("c4a3".into()),
            to: to.into(),
            again: false,
        };
        assert_eq!(leaves_to("c5a1", &v("c5a1", "c4a3")), "(end)");
        assert_eq!(leaves_to("C5A1", &v("C5A1", "c4a3")), "(end)");
        assert_eq!(leaves_to("c4a3", &v("c4a3", "c5a1")), "c5a1");
        assert_eq!(crate::campaign::last_map(), "c5a1");
    }

    #[test]
    fn a_gap_in_the_wall_is_found() {
        let b = room(true);
        let nav = Nav::build(&b);
        assert!(nav.nodes.iter().all(|n| n.feet.abs() < 0.5 && !n.crouch));
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(r.reached, "{r:?}");
        // it went round through the gap: some point with y above 384 near the wall
        let through = r.legs[0].path.iter().any(|&(n, _)| {
            let p = nav.feet(n);
            (480.0..=544.0).contains(&p[0]) && p[1] > 384.0
        });
        assert!(through);
    }

    #[test]
    fn a_closed_wall_is_not_walked_through() {
        let b = room(false);
        let nav = Nav::build(&b);
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(!r.reached);
        let short = r.short_by.unwrap();
        assert!(short > 300.0 && short < 600.0, "{short}");
        // still as far as the user can get: one leg to the place
        // nearest the exit, aimed at the exit, so the bot walks it
        // (R737)
        let leg = r.legs.last().expect("a leg toward the exit");
        let end = nav.feet(leg.path.last().unwrap().0);
        assert!((dist(end, leg.aim) - short).abs() < 1.0, "{end:?} {short}");
        assert_eq!(leg.end, "change level");
    }

    #[test]
    fn steps_up_to_18_walked_higher_jumped_more_not() {
        for (h, ok, jumped) in [
            (16.0, true, false),
            (40.0, true, true),
            (64.0, false, false),
        ] {
            let mut b = room(false);
            // replace the wall with a ledge the whole width
            b.solid[0] = ([480.0, 0.0, 0.0], [1024.0, 512.0, h]);
            let nav = Nav::build(&b);
            let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
            assert_eq!(r.reached, ok, "height {h}: {r:?}");
            if ok {
                let j = r.legs[0].path.iter().any(|p| p.1 == Act::Jump);
                assert_eq!(j, jumped, "height {h}");
            }
        }
    }

    #[test]
    fn a_vent_is_crawled() {
        let mut b = room(false);
        // the wall gets a 48-high hole at the floor (ducked is 36 high)
        b.solid[0] = ([480.0, 0.0, 48.0], [544.0, 512.0, 256.0]);
        b.solid.push(([480.0, 0.0, 0.0], [544.0, 200.0, 48.0]));
        b.solid.push(([480.0, 264.0, 0.0], [544.0, 512.0, 48.0]));
        let nav = Nav::build(&b);
        assert!(nav.nodes.iter().any(|n| n.crouch));
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(r.reached, "{r:?}");
        assert!(r.legs[0].path.iter().any(|p| p.1 == Act::Crouch));
    }

    /// K13, c2a1b to c2a1a: an entry box holding two floors (a ledge 80
    /// up and the floor beside it) starts the route where the last map's
    /// route really left the user, carried across, not on the floor that
    /// has the most room.
    #[test]
    fn a_two_floor_entry_starts_where_he_was_carried() {
        let mut b = room(false);
        b.solid.push(([0.0, 0.0, 0.0], [200.0, 512.0, 80.0]));
        let nav = Nav::build(&b);
        let entry = ([150.0, 100.0, 0.0], [260.0, 200.0, 160.0]);
        let feet = |c| start_in(&b, &nav, entry, c).map(|i| nav.feet(i)[2]);
        assert_eq!(feet(Some([240.0, 150.0, 0.0])), Some(0.0));
        assert_eq!(feet(Some([170.0, 150.0, 80.0])), Some(80.0));
    }

    #[test]
    fn a_locked_door_sends_the_route_to_its_button_first() {
        let mut b = room(false);
        // the wall gets a door-sized hole filled by a door
        b.solid[0] = ([480.0, 0.0, 0.0], [544.0, 200.0, 256.0]);
        b.solid.push(([480.0, 300.0, 0.0], [544.0, 512.0, 256.0]));
        b.solid.push(([480.0, 200.0, 128.0], [544.0, 300.0, 256.0]));
        b.ents
            .push(ent(&[("classname", "func_door"), ("targetname", "gate")]));
        b.parts
            .push((2, Kind::Door, [496.0, 200.0, 0.0], [528.0, 300.0, 128.0]));
        // the button fires a multi_manager that fires the door
        b.ents.push(ent(&[
            ("classname", "multi_manager"),
            ("targetname", "mm"),
            ("gate", "0.5"),
        ]));
        b.ents.push(ent(&[
            ("classname", "func_button"),
            ("target", "mm"),
            ("mins", "100 480 40"),
            ("maxs", "116 496 56"),
        ]));
        let nav = Nav::build(&b);
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(r.reached, "{r:?}");
        assert_eq!(r.legs.len(), 2, "{r:?}");
        assert!(
            r.legs[0].end.starts_with("use func_button"),
            "{}",
            r.legs[0].end
        );
        assert!(r.legs[1].path.iter().any(|p| p.1 == Act::Door(2)));
    }

    #[test]
    fn a_touch_door_needs_nothing() {
        let mut b = room(false);
        b.solid[0] = ([480.0, 0.0, 0.0], [544.0, 200.0, 256.0]);
        b.solid.push(([480.0, 300.0, 0.0], [544.0, 512.0, 256.0]));
        b.solid.push(([480.0, 200.0, 128.0], [544.0, 300.0, 256.0]));
        b.ents.push(ent(&[("classname", "func_door")]));
        b.parts
            .push((2, Kind::Door, [496.0, 200.0, 0.0], [528.0, 300.0, 128.0]));
        let nav = Nav::build(&b);
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(r.reached && r.legs.len() == 1, "{r:?}");
    }

    /// c2a3e: a train's passing breaks a crate; the trigger that starts the
    /// train is what opens the way.
    #[test]
    fn what_a_train_breaks_is_opened_by_what_starts_it() {
        let ents = [
            ent(&[("classname", "trigger_once"), ("target", "go")]),
            ent(&[
                ("classname", "multi_manager"),
                ("targetname", "go"),
                ("wall", "4"),
            ]),
            ent(&[
                ("classname", "func_tracktrain"),
                ("targetname", "wall"),
                ("target", "p1"),
            ]),
            ent(&[
                ("classname", "path_track"),
                ("targetname", "p1"),
                ("target", "p2"),
            ]),
            ent(&[
                ("classname", "path_track"),
                ("targetname", "p2"),
                ("message", "box"),
            ]),
        ];
        assert_eq!(opener(&ents, &firers(&ents), "box"), Some(Opener::Touch(0)));
    }

    /// c2a3e: the way out lies on a ledge only a crate's top reaches; and a
    /// grating under the user is broken to the floor below.
    #[test]
    fn a_crate_is_stood_on_and_a_grating_broken_through() {
        let entry = ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]);
        let mut b = room(true);
        // the far half a ledge 80 up: over the jump from the floor
        b.solid.push(([544.0, 0.0, 0.0], [1024.0, 512.0, 80.0]));
        b.ents[1] = ent(&[
            ("classname", "trigger_changelevel"),
            ("map", "next"),
            ("mins", "900 0 80"),
            ("maxs", "1024 512 208"),
        ]);
        let nav = Nav::build(&b);
        assert!(!route(&b, &nav, entry, &[1]).reached, "80 is over his jump");
        b.ents.push(ent(&[("classname", "func_breakable")]));
        b.parts.push((
            2,
            Kind::Breakable,
            [480.0, 400.0, 0.0],
            [544.0, 496.0, 40.0],
        ));
        let nav = Nav::build(&b);
        let r = route(&b, &nav, entry, &[1]);
        assert!(r.reached, "{r:?}");
        // one that breaks under the weight is no step
        b.ents[2] = ent(&[("classname", "func_breakable"), ("spawnflags", "4")]);
        let nav = Nav::build(&b);
        assert!(!route(&b, &nav, entry, &[1]).reached);

        // a grating across the whole room, 120 over the floor: the user
        // starts on it, the way out is under it
        let mut b = room(true);
        b.ents.push(ent(&[("classname", "func_breakable")]));
        b.parts.push((
            2,
            Kind::Breakable,
            [0.0, 0.0, 112.0],
            [1024.0, 512.0, 120.0],
        ));
        b.ents[1] = ent(&[
            ("classname", "trigger_changelevel"),
            ("map", "next"),
            ("mins", "900 0 0"),
            ("maxs", "1024 512 80"),
        ]);
        let nav = Nav::build(&b);
        let r = route(&b, &nav, ([48.0, 48.0, 120.0], [80.0, 80.0, 192.0]), &[1]);
        assert!(r.reached, "{r:?}");
    }

    #[test]
    fn a_ladder_is_climbed() {
        let mut b = room(false);
        b.solid[0] = ([480.0, 0.0, 0.0], [1024.0, 512.0, 160.0]);
        b.room.1[2] = 400.0;
        b.ents[1] = ent(&[
            ("classname", "trigger_changelevel"),
            ("map", "next"),
            ("mins", "900 0 160"),
            ("maxs", "1024 512 300"),
        ]);
        b.ents.push(ent(&[("classname", "func_ladder")]));
        b.parts
            .push((2, Kind::Ladder, [464.0, 200.0, 0.0], [480.0, 260.0, 170.0]));
        let nav = Nav::build(&b);
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(r.reached, "{r:?}");
        assert!(r.legs[0].path.iter().any(|p| p.1 == Act::Climb));
    }

    #[test]
    fn a_train_lift_is_ridden() {
        let mut b = room(false);
        b.solid[0] = ([480.0, 0.0, 0.0], [1024.0, 512.0, 160.0]);
        b.room.1[2] = 400.0;
        b.ents[1] = ent(&[
            ("classname", "trigger_changelevel"),
            ("map", "next"),
            ("mins", "900 0 160"),
            ("maxs", "1024 512 300"),
        ]);
        // a 96-square platform 8 thick beside the ledge, built at the
        // bottom; its corners: down (centre z 4) and up (centre z 156)
        b.ents
            .push(ent(&[("classname", "func_train"), ("target", "p1")]));
        b.parts
            .push((2, Kind::Wall, [384.0, 200.0, 0.0], [480.0, 296.0, 8.0]));
        b.ents.push(ent(&[
            ("classname", "path_corner"),
            ("targetname", "p1"),
            ("origin", "432 248 4"),
            ("target", "p2"),
        ]));
        b.ents.push(ent(&[
            ("classname", "path_corner"),
            ("targetname", "p2"),
            ("origin", "432 248 156"),
            ("target", "p1"),
        ]));
        let nav = Nav::build(&b);
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(r.reached, "{r:?}");
        assert!(r.legs[0].path.iter().any(|p| p.1 == Act::Lift(2)));
        // named and started by a button (c1a3a's lift): the button first
        b.ents[2] = ent(&[
            ("classname", "func_train"),
            ("target", "p1"),
            ("targetname", "lift"),
        ]);
        b.ents.push(ent(&[
            ("classname", "func_button"),
            ("target", "lift"),
            ("mins", "300 100 40"),
            ("maxs", "304 108 48"),
        ]));
        let nav = Nav::build(&b);
        let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
        assert!(r.reached, "{r:?}");
        assert!(
            r.legs.len() == 2 && r.legs[0].end.starts_with("use func_button"),
            "{r:?}"
        );
        assert!(r.legs[1].path.iter().any(|p| p.1 == Act::Lift(2)));
    }

    #[test]
    fn a_gap_is_jumped_only_as_far_as_the_jump_reaches() {
        for (gap, ok) in [(128.0, true), (320.0, false)] {
            let mut b = room(false);
            // no wall; a pit across the room from x 480 to 480 + gap
            b.solid[0] = ([0.0, 0.0, -64.0], [0.0, 0.0, -64.0]);
            b.solid[1] = ([0.0, 0.0, -64.0], [480.0, 512.0, 0.0]);
            b.solid
                .push(([480.0 + gap, 0.0, -64.0], [1024.0, 512.0, 0.0]));
            b.room.0[2] = -600.0;
            let nav = Nav::build(&b);
            let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
            assert_eq!(r.reached, ok, "gap {gap}: {r:?}");
            if ok {
                assert!(r.legs[0].path.iter().any(|p| p.1 == Act::Jump));
            }
        }
    }

    #[test]
    fn a_teleport_and_a_push_carry_him() {
        for push in [false, true] {
            let b0 = room(false);
            let mut b = b0;
            if push {
                // a pad that throws the user up and over the wall
                b.ents.push(ent(&[
                    ("classname", "trigger_push"),
                    ("speed", "800"),
                    ("angles", "-60 0 0"),
                    ("mins", "300 0 0"),
                    ("maxs", "400 512 64"),
                ]));
                b.room.1[2] = 1200.0;
                b.solid[0].1[2] = 200.0;
            } else {
                b.ents.push(ent(&[
                    ("classname", "trigger_teleport"),
                    ("target", "there"),
                    ("mins", "300 0 0"),
                    ("maxs", "400 512 64"),
                ]));
                b.ents.push(ent(&[
                    ("classname", "info_teleport_destination"),
                    ("targetname", "there"),
                    ("origin", "700 256 36"),
                ]));
            }
            let nav = Nav::build(&b);
            let r = route(&b, &nav, ([48.0, 48.0, 0.0], [80.0, 80.0, 72.0]), &[1]);
            assert!(r.reached, "push {push}: {r:?}");
            assert!(
                r.legs[0].path.iter().any(|p| p.1 == Act::Jump),
                "push {push}"
            );
        }
    }

    #[test]
    fn openers_follow_chains_and_stop_at_the_player() {
        let ents = vec![
            ent(&[("classname", "func_door"), ("targetname", "d")]),
            ent(&[
                ("classname", "trigger_relay"),
                ("targetname", "r"),
                ("target", "d"),
            ]),
            ent(&[
                ("classname", "multisource"),
                ("targetname", "ms"),
                ("target", "r"),
            ]),
            ent(&[("classname", "trigger_once"), ("target", "ms")]),
            ent(&[("classname", "trigger_auto"), ("target", "x")]),
            ent(&[("classname", "func_door"), ("targetname", "x")]),
        ];
        let f = firers(&ents);
        assert_eq!(opener(&ents, &f, "d"), Some(Opener::Touch(3)));
        assert_eq!(opener(&ents, &f, "x"), Some(Opener::Auto));
        assert_eq!(opener(&ents, &f, "nothing"), None);
        // a loop ends
        let ents = vec![
            ent(&[
                ("classname", "trigger_relay"),
                ("targetname", "a"),
                ("target", "b"),
            ]),
            ent(&[
                ("classname", "trigger_relay"),
                ("targetname", "b"),
                ("target", "a"),
            ]),
        ];
        let f = firers(&ents);
        assert_eq!(opener(&ents, &f, "a"), None);
    }

    /// c1a1c's lift: its button shuts the doors, the doors' `netname`
    /// fires a multi_manager, that fires the level change; a second button
    /// is held by a master and does nothing yet.
    #[test]
    fn a_lift_s_level_change_goes_back_to_its_free_button() {
        let ents = vec![
            ent(&[("classname", "trigger_changelevel"), ("targetname", "go")]),
            ent(&[
                ("classname", "multi_manager"),
                ("targetname", "delay"),
                ("go", "1"),
            ]),
            ent(&[
                ("classname", "func_door"),
                ("targetname", "doors"),
                ("netname", "delay"),
            ]),
            ent(&[
                ("classname", "func_button"),
                ("target", "doors"),
                ("master", "lock"),
            ]),
            ent(&[("classname", "func_button"), ("target", "doors")]),
        ];
        let f = firers(&ents);
        assert_eq!(opener(&ents, &f, "go"), Some(Opener::Press(4)));
    }

    #[test]
    fn entities_parse() {
        let t = "{\n\"classname\" \"worldspawn\"\n\"wad\" \"a;b\"\n}\n{\n\"classname\" \"light\"\n\"origin\" \"1 -2 3.5\"\n}\n";
        let e = parse_ents(t);
        assert_eq!(e.len(), 2);
        assert_eq!(e[1].origin(), [1.0, -2.0, 3.5]);
        assert_eq!(e[0].get("wad"), Some("a;b"));
        // cut short: no panic, the whole ones kept
        assert_eq!(parse_ents("{ \"a\" \"b\" } { \"c\" ").len(), 1);
    }

    /// A BSP written by hand: one box room's hull 1, read back.
    fn tiny_bsp() -> Vec<u8> {
        // the room x,y,z in 0..256: hull 1 empty inside 16 < x < 240,
        // 16 < y < 240, 36 < z < 220; hull 3 the same with 18 < z < 238
        let mut planes: Vec<(V3, f32)> = Vec::new();
        for (lo, hi) in [(36.0, 220.0), (18.0, 238.0)] {
            planes.extend([
                ([1.0, 0.0, 0.0], 16.0),
                ([1.0, 0.0, 0.0], 240.0),
                ([0.0, 1.0, 0.0], 16.0),
                ([0.0, 1.0, 0.0], 240.0),
                ([0.0, 0.0, 1.0], lo),
                ([0.0, 0.0, 1.0], hi),
            ]);
        }
        // node k tests plane k; even planes: in front goes on, behind is
        // solid; odd planes: behind goes on, in front is solid
        let mut clip = Vec::new();
        for k in 0..12i16 {
            let next = if k % 6 == 5 { -1 } else { k + 1 };
            let kids = if k % 2 == 0 { [next, -2] } else { [-2, next] };
            clip.push((k as i32, kids));
        }
        let ents = b"{\n\"classname\" \"worldspawn\"\n}\n\0".to_vec();
        let mut lumps: Vec<Vec<u8>> = vec![Vec::new(); 15];
        lumps[0] = ents;
        for (n, d) in planes {
            for f in n.iter().chain([d].iter()) {
                lumps[1].extend(f.to_le_bytes());
            }
            lumps[1].extend(0i32.to_le_bytes());
        }
        for (p, k) in clip {
            lumps[9].extend(p.to_le_bytes());
            lumps[9].extend(k[0].to_le_bytes());
            lumps[9].extend(k[1].to_le_bytes());
        }
        for f in [0.0f32, 0.0, 0.0, 256.0, 256.0, 256.0, 0.0, 0.0, 0.0] {
            lumps[14].extend(f.to_le_bytes());
        }
        for h in [-1i32, 0, 0, 6, 0, 0, 0] {
            lumps[14].extend(h.to_le_bytes());
        }
        let mut out = 30i32.to_le_bytes().to_vec();
        let mut off = 4 + 15 * 8;
        let mut body: Vec<u8> = Vec::new();
        for l in &lumps {
            out.extend((off as i32).to_le_bytes());
            out.extend((l.len() as i32).to_le_bytes());
            body.extend(l);
            off += l.len();
        }
        out.extend(body);
        out
    }

    #[test]
    fn a_hand_made_bsp_reads_and_its_hull_answers() {
        let bsp = Bsp::parse(&tiny_bsp()).unwrap();
        assert_eq!(bsp.ents.len(), 1);
        assert_eq!(bsp.hull_contents(0, 1, [128.0, 128.0, 128.0]), -1);
        assert_eq!(bsp.hull_contents(0, 1, [8.0, 128.0, 128.0]), -2);
        assert_eq!(bsp.hull_contents(0, 1, [128.0, 128.0, 30.0]), -2);
        assert_eq!(bsp.hull_contents(0, 1, [128.0, 250.0, 128.0]), -2);
        assert_eq!(bsp.hull_contents(0, 3, [128.0, 128.0, 30.0]), -1);
        let l = Level::new(bsp);
        let nav = Nav::build(&l);
        // one floor per column inside, feet at 0 (36 less the half height)
        assert!(!nav.nodes.is_empty());
        assert!(
            nav.nodes.iter().all(|n| n.feet.abs() < 0.5),
            "{:?}",
            &nav.nodes[..3]
        );
    }

    #[test]
    fn bad_bsps_are_errors_not_panics() {
        let good = tiny_bsp();
        assert!(Bsp::parse(&[]).is_err());
        let mut v = good.clone();
        v[0] = 29;
        assert!(Bsp::parse(&v).is_err());
        // every cut and every flipped byte of the header: never a panic
        for n in 0..good.len() {
            let _ = Bsp::parse(&good[..n]);
        }
        for i in 0..(4 + 15 * 8) {
            let mut v = good.clone();
            v[i] ^= 0x80;
            let _ = Bsp::parse(&v);
        }
        // a clip node pointing past the end
        let mut v = good.clone();
        let off = i32::from_le_bytes(v[4 + 9 * 8..4 + 9 * 8 + 4].try_into().unwrap()) as usize;
        v[off + 4..off + 6].copy_from_slice(&999i16.to_le_bytes());
        assert!(Bsp::parse(&v).is_err());
    }

    #[test]
    fn a_scene_that_carries_him_off_is_where_his_play_starts() {
        let far = [-2616.0, 376.0, 696.0];
        let mut here = Links {
            starts: vec![[0.0, 0.0, 40.0]],
            ..Links::default()
        };
        let graph = |l: &Links| BTreeMap::from([("m".to_string(), l.clone())]);
        let stood = entry_via(&graph(&here), "m", None, None).unwrap();
        assert!(stood.0[0] <= 0.0 && 0.0 <= stood.1[0]);
        // a scene's teleport elsewhere in the map: not the start
        here.scenes = vec![(([500.0; 3], [600.0; 3]), far)];
        assert_eq!(entry_via(&graph(&here), "m", None, None).unwrap(), stood);
        // one under the feet
        here.scenes = vec![(([-64.0, -64.0, 0.0], [64.0, 64.0, 16.0]), far)];
        let b = entry_via(&graph(&here), "m", None, None).unwrap();
        assert!((0..3).all(|k| b.0[k] < far[k] && far[k] < b.1[k]), "{b:?}");
    }

    #[test]
    fn a_level_change_ridden_through_starts_at_the_ride_s_stop() {
        let at = |z: f32| ([-100.0, -100.0, z], [100.0, 100.0, z + 20.0]);
        let side = |to: &str, z: f32, stops: Vec<V3>| Links {
            out: vec![Link {
                to: to.to_string(),
                landmark: "shaft".into(),
                ent: 0,
                bbox: at(z),
                use_only: false,
            }],
            landmarks: HashMap::from([("shaft".to_string(), [0.0, 0.0, z])]),
            stops,
            ..Links::default()
        };
        let mut g = BTreeMap::from([
            (
                "low".to_string(),
                side("high", 500.0, vec![[0.0, 0.0, 0.0]]),
            ),
            (
                "high".to_string(),
                side("low", 50.0, vec![[0.0, 0.0, 400.0], [900.0, 0.0, 90.0]]),
            ),
        ]);
        let b = entry_via(&g, "high", Some("low"), None).unwrap();
        assert!(b.0[2] < 400.0 && 400.0 < b.1[2], "{b:?}");
        // no stop over it: in the trigger, as a doorway's
        g.get_mut("high").unwrap().stops.clear();
        let b = entry_via(&g, "high", Some("low"), None).unwrap();
        assert_eq!((b.0[2], b.1[2]), (50.0, 70.0));
    }

    #[test]
    fn two_maps_joined_twice_are_entered_where_the_last_was_left() {
        // c2a5w and c2a5x: ways a (x -896) and b (x 640) each way, the
        // landmarks 1408 apart in y
        let door = |to: &str, lm: &str, x: f32, y: f32| Link {
            to: to.to_string(),
            landmark: lm.to_string(),
            ent: 0,
            bbox: ([x - 64.0, y - 8.0, 0.0], [x + 64.0, y + 8.0, 100.0]),
            use_only: false,
        };
        let map = |to: &str, y: f32| Links {
            out: vec![door(to, "a", -896.0, y), door(to, "b", 640.0, y)],
            landmarks: HashMap::from([
                ("a".to_string(), [-896.0, y, 0.0]),
                ("b".to_string(), [640.0, y, 0.0]),
            ]),
            ..Links::default()
        };
        let g = BTreeMap::from([
            ("w".to_string(), map("x", 448.0)),
            ("x".to_string(), map("w", -960.0)),
        ]);
        let mid = |b: (V3, V3)| (b.0[0] + b.1[0]) / 2.0;
        // left by b: entered by b, not the first in the list
        let by_b = entry_via(&g, "x", Some("w"), Some("b")).unwrap();
        assert_eq!(mid(by_b), 640.0, "{by_b:?}");
        // by a, or not said (the first): a
        assert_eq!(
            mid(entry_via(&g, "x", Some("w"), Some("a")).unwrap()),
            -896.0
        );
        assert_eq!(mid(entry_via(&g, "x", Some("w"), None).unwrap()), -896.0);
        // a landmark no way has: the first, never nothing
        assert_eq!(
            mid(entry_via(&g, "x", Some("w"), Some("zz")).unwrap()),
            -896.0
        );
        // how far a point is from a way's box
        let b = door("x", "b", 640.0, 0.0).bbox;
        assert_eq!(box_dist(b, [640.0, 0.0, 50.0]), 0.0);
        assert_eq!(box_dist(b, [640.0, 108.0, 50.0]), 100.0);
    }

    #[test]
    fn the_campaign_walk_visits_every_map_and_comes_back_for_branches() {
        let mut g = BTreeMap::new();
        let mk = |to: &[&str]| Links {
            out: to
                .iter()
                .map(|t| Link {
                    to: t.to_string(),
                    landmark: String::new(),
                    ent: 0,
                    bbox: ([0.0; 3], [0.0; 3]),
                    use_only: false,
                })
                .collect(),
            ..Links::default()
        };
        // a -> hub; hub -> b1, b2, end; b1 -> hub; b2 -> hub
        g.insert("a".to_string(), mk(&["hub"]));
        g.insert("hub".to_string(), mk(&["a", "b1", "b2", "end"]));
        g.insert("b1".to_string(), mk(&["hub"]));
        g.insert("b2".to_string(), mk(&["hub"]));
        g.insert("end".to_string(), mk(&["hub"]));
        let w = walk("a", &g, &mut |_, _, _| true);
        let seen: HashSet<&str> = w.iter().map(|v| v.to.as_str()).collect();
        for m in ["hub", "b1", "b2", "end"] {
            assert!(seen.contains(m), "{w:?}");
        }
        // each step leaves the map the last one entered
        for p in w.windows(2) {
            assert_eq!(p[0].to, p[1].map);
            assert_eq!(p[1].from.as_deref(), Some(p[0].map.as_str()));
        }
    }

    #[test]
    fn campaign_names() {
        assert!(is_campaign("c0a0") && is_campaign("c2a5w") && is_campaign("c5a1"));
        assert!(!is_campaign("crossfire") && !is_campaign("t0a0") && !is_campaign("contamination"));
    }
}
