//! A moving list composed by the 3D core (R414 route (a),
//! `docs/design/list-3d-compose.md`, build step 3).
//!
//! A list's rows are translucent glass over the window's still backdrop,
//! so every pixel of its window changes as it moves, and moving composed
//! pixels would drag the backdrop (a look change). Here the window is
//! composed from two textures instead:
//!
//! - **The rows ring** (`rp_mbx3d_render::ring`, 512 x 512 ARGB8888, V
//!   wraps): the list's rows drawn alone by the CPU renderer (the look's
//!   reference: exact by construction), twiddled in. A row is drawn again
//!   only when its key changes (`rp_draw::changes::content_keys`: the
//!   commands drawing it, in content co-ordinates), so a fling draws only
//!   the rows it shows.
//! - **The backdrop**: the window's floor picture (RGB565, already the
//!   screen's own values: exact), copied into a texture once per picture.
//!
//! **Per-tile layers** (rule 0, the design's "build step 3"): the scene
//! holds a few whole-window objects (the backdrop, the ring translucent,
//! the ring opaque, and a band object per 8-pixel column sampling the ring
//! at a constant U), and each 8 x 16 tile lists only those its kind needs
//! (`Renderer::set_select`): content tiles the backdrop and the ring,
//! banded glass the backdrop and its column's band (each row one colour:
//! the row's own texel, exact, 16 texels a tile), opaque rows the ring
//! alone, empty glass the backdrop alone. The kinds come from per-row
//! class bits worked out as the rows are drawn.
//!
//! **The glass streaks** (R536; 2026-12-05): Aero glass in a window reads
//! the backdrop's copy lit by the streaks
//! (`Mbx2dRenderer::set_floor_frost`), and the streaks stay where they are
//! on the screen while the glass moves, so they can be in neither the
//! ring's texels (they move) nor one backdrop (lit only under glass). The
//! lit copy is a second backdrop texture, and each Aero panel of the list
//! is three opaque quads of it between the backdrop and the rows
//! ([`lit_pieces`]): the 2D path's very pixels under the same glass, for
//! three small objects a panel and no texel blended twice (the core's
//! hidden-surface removal textures only the lit copy there).
//!
//! **The window's edge** (the second blocker): the core writes whole
//! tiles and dithers from the target's first pixel, so the area composed
//! starts on the screen's 4-pixel grid inside the window and is whole
//! tiles (at most the ring's 512 rows); the rest of the window stays in
//! the 2D frame, drawn there by its own path first (G2).
//!
//! The 32-bit texel's alpha in blending is **untested on the X51v**
//! (R419): this path is built and host-tested, never claimed to work on
//! the device before that check.

use rp_draw::changes::{content_keys, over_key};
use rp_draw::{Cmd, FADE_H, Frame, NO_CLIP, Rect};
use rp_gfx::layer::{Layer, PlaneFormat};
use rp_gfx::render::CpuRenderer;
use rp_hal_api::RegisterBus;
use rp_mbx_render::LocalMem;
use rp_mbx3d_render::{self as r3d, Draw, KINDS, Paint, RING, Texture, UV_ONE, twiddle};

use crate::{ClientId, Graphics, Handle};

/// The widest window composed (the screen's).
pub const MAX_W: usize = 480;
/// Rows the CPU draws at a time (one tile row).
pub const STRIP_ROWS: usize = 16;
/// Ring rows: content row `y` lives in ring row `y mod 512`.
const RING_ROWS: usize = RING as usize;
/// Tile rows the area may have.
const TILE_ROWS: usize = RING_ROWS / 16;
/// 8-pixel columns the area may have.
const COLS: usize = MAX_W / 8;
/// The strip, then each ring row's key (two words), this frame's keys
/// (two words a row), and each ring row's class bits (three masks of two
/// words: all opaque, all clear, one colour, a bit an 8-pixel column).
const STRIP: usize = MAX_W * STRIP_ROWS;
pub(crate) const KEYS: usize = STRIP;
pub(crate) const NOW: usize = KEYS + 2 * RING_ROWS;
const CLASSES: usize = NOW + 2 * RING_ROWS;
/// Rows drawn while a render samples the ring, kept in the program's RAM
/// until it ends ([`Graphics::rows_ahead`]): their keys, class bits and
/// pixels. Four strips: what a hard flick scrolls in two refreshes. With
/// two, a flick that once took two refreshes a frame moved ~51 rows in each
/// (Radio's stations, today-0272; Music's Songs), the 19 past the 32 kept
/// were drawn with the core idle after its render, and so every frame after
/// it took two as well: it never got back to one refresh, where 26 rows a
/// frame fit.
const STAGE_ROWS: usize = 4 * STRIP_ROWS;
const STAGE_KEYS: usize = CLASSES + 8 * RING_ROWS;
const STAGE_CLASSES: usize = STAGE_KEYS + 2 * STAGE_ROWS;
const STAGE_PX: usize = STAGE_CLASSES + 8 * STAGE_ROWS;
/// Words of RAM the compose takes ([`Graphics::lend_rows`]): ~178 KB,
/// SDRAM the program lends (its RAM pool), not its zeroed RAM. Four
/// masks a row (R592: the fourth, a 32-pixel band's one colour, for the
/// wide layout).
pub const WORDS: usize = STAGE_PX + MAX_W * STAGE_ROWS;

/// Rows a list standing still may have changed and stay the 3D core's: a
/// row pressed or let go (44 and its edges).
const STILL_ROWS: u32 = 64;

/// The scene's slots, in drawing order: the backdrop, the lit backdrop's
/// pieces under the list's Aero panels ([`LIT`] on, R536), the ring
/// translucent and opaque, and the band objects from [`BAND`] on, one a
/// pair of 8-pixel columns (16 pixels: the 30 slots the lit pieces took
/// were the bands' second halves, R536).
const BACK: usize = 0;
const LIT: usize = 1;
/// Lit pieces a frame may hold (three a panel: fourteen panels in the
/// area, in the wide layout; more goes by the 2D path, [`Why::Glass`]).
pub const LITS: usize = 43;
/// The list's top and bottom edges faded into the page ([`Cmd::Fade`]):
/// the backdrop's own texture over the rows, its alpha on the quad's
/// corners. No pixel is drawn or stored for them, moving or still.
const FADES: usize = OVER - 2;
/// The overlay (R420): what lies over the list in its area (Contacts'
/// letter strip), one quad over its box of tiles, drawn last. Every kind
/// allows it; the selection lists it only in the tiles it touches.
const OVER: usize = r3d::MAX_SLOTS - 1;
/// A still list under an overlay of more than one part in this of its area
/// is the 2D engine's.
const OVER_SHARE: u32 = 4;
/// Tile kinds and the objects each lists (drawn in slot order).
const CONTENT: u8 = 0;
const BANDED: u8 = 1;
const OPAQUE: u8 = 2;
const BARE: u8 = 3;

/// Where the scene's objects sit (R592). The narrow layout (every list
/// with up to ten Aero panels in its area): thirty lit pieces, then the
/// ring, then thirty band objects of 16 pixels. The wide (eleven to
/// fifteen panels, App background's fourteen style cards; before, the 2D
/// path, 15-40 ms of CPU and 12-17 ms of the engine a frame against
/// 0.5 ms composed, run os-0012: 183 frames): forty-five lit pieces and
/// fifteen band objects of 32 pixels. Rule 0: a compositor with no slot
/// limit (Windows' DWM, Android's SurfaceFlinger) gives each surface a
/// layer; the 2700G's 64 slots can't, so ours trades band width for lit
/// pieces only in the frames that need the room, and a frame of the
/// narrow layout is the same scene as before to the slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    /// Lit pieces.
    lits: usize,
    /// The band objects' width in pixels (16 or 32).
    band_px: u16,
}

impl Layout {
    const NARROW: Self = Self {
        lits: 28,
        band_px: 16,
    };
    const WIDE: Self = Self {
        lits: LITS,
        band_px: 32,
    };
    /// The layout for `n` lit pieces.
    const fn of(n: usize) -> Self {
        if n <= Self::NARROW.lits {
            Self::NARROW
        } else {
            Self::WIDE
        }
    }
    const fn rows(self) -> usize {
        LIT + self.lits
    }
    const fn solid(self) -> usize {
        self.rows() + 1
    }
    const fn band(self) -> usize {
        self.solid() + 1
    }
    /// Band objects: one a band's columns.
    const fn bands(self) -> usize {
        COLS / (self.band_px as usize / 8)
    }
    /// The class mask a banded tile reads (`classes`' third or fourth).
    const fn band_mask(self) -> usize {
        if self.band_px == 16 { 2 } else { 3 }
    }
    const fn allow(self) -> [u64; KINDS] {
        let lit = ((1u64 << self.lits) - 1) << LIT;
        let last = 1 << OVER | 3 << FADES;
        [
            1 << BACK | lit | 1 << self.rows() | last,
            1 << BACK | lit | ((1 << self.bands()) - 1) << self.band() | last,
            1 << self.solid() | last,
            1 << BACK | lit | last,
        ]
    }
}
// Both layouts end at the fades' slots, the overlay's after them the last.
const _: () = assert!(Layout::NARROW.band() + Layout::NARROW.bands() == FADES);
const _: () = assert!(Layout::WIDE.band() + Layout::WIDE.bands() == FADES);
/// The ring, the backdrop, its lit copy and the overlay (1 MiB, 512 KiB,
/// 512 KiB and 1 MiB of the 2700G's pool; the lit copy only while a list
/// has Aero glass, the overlay only while it has one).
const QUOTA: u32 = 6 << 19;
/// The backdrop texture's side code (512).
const BACK_CODE: u8 = 6;

/// Why a frame's list wasn't composed (it went by the 2D path).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No moving list in the frame.
    NoList,
    /// The program lent no 3D state or no RAM for the rows.
    No3d,
    /// The page layer or a commit is up (ADR-0034 amendment P rules 2, 4).
    Layer,
    /// The window holds no whole tile on the dither's grid.
    Small,
    /// The window's floor isn't the backdrop picture.
    Floor,
    /// Something drawn before the list (under it) draws inside the area,
    /// or after it something that sets its pixels (a fill: no overlay).
    Covered,
    /// Another client's scene is open.
    Scene,
    /// No room, its check unnamed (none returns it since R581's names
    /// below; kept so the reasons' numbers in older logs still read).
    Memory,
    /// Nothing inside the area changed and no scene of ours is open.
    Still,
    /// The list's Aero glass can't have the streaks under it here (R536):
    /// a panel crosses the area's sides, or more panels than the lit
    /// pieces' slots hold.
    Glass,
    /// No room (R581, each check named so a refused frame proves which):
    /// the CPU's strip of rows is no layer.
    RoomStrip,
    /// No client within the quota.
    RoomClient,
    /// The scene couldn't be made again in its room.
    RoomScene,
    /// No block for the ring.
    RoomRing,
    /// The ring's texture refused.
    RoomRingTexture,
    /// A lit piece's draw refused by the renderer.
    RoomLit,
    /// No block for the backdrop's copy, or its texture refused.
    RoomBack,
    /// The overlay's rows not stored.
    RoomRows,
    /// The list's rows not stored in the ring.
    RoomRingRows,
    /// A list layer's draw refused by the renderer.
    RoomLayer,
    /// An app's window opening (K9, os-0037 on the X51v: Notes' list
    /// composed on the 3D core during its opening, the opening's frames
    /// held 334 passes by the engine, 16 fps; refused in depth alone, the
    /// list's ring still built in the opening's first frames, 736 rows, and
    /// the list apps still opened at 22-25 fps against 34-43 for the rest):
    /// the list draws by 2D until the window lands.
    Depth,
    /// Most of the list's rows are new to the ring (a page just opened, a
    /// tab, a jump by letter) and the program draws them in its idle
    /// passes ([`Graphics::rows_warm`]): the 2D path until then (R813).
    Cold,
}

impl Why {
    /// How many reasons there are.
    pub const COUNT: usize = Self::Cold as usize + 1;
    /// Each reason in a few words, by `Why as usize`, for the run's log.
    pub const NAMES: [&'static str; Self::COUNT] = [
        "no list",
        "no 3D state lent",
        "the page layer up",
        "too small",
        "the floor not the backdrop",
        "covered",
        "another scene open",
        "no room",
        "still",
        "glass",
        "no room (strip)",
        "no room (client)",
        "no room (scene)",
        "no room (ring)",
        "no room (ring texture)",
        "no room (lit)",
        "no room (backdrop)",
        "no room (rows)",
        "no room (ring rows)",
        "no room (layer)",
        "an opening in depth",
        "its rows drawn while still first",
    ];

    /// Whether it is a refusal for room ([`Why::Memory`] or a named one).
    #[must_use]
    pub const fn room(self) -> bool {
        matches!(self, Self::Memory)
            || (self as usize > Self::Glass as usize && self as usize <= Self::RoomLayer as usize)
    }
}

/// How many of a moving frame's parts are timed ([`Stats::spent`]).
pub const SPENT: usize = 9;

/// What the compose has done, for the run's log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames whose list the 3D core composed.
    pub frames: u32,
    /// Rows the CPU drew into the ring.
    pub rows: u32,
    /// Tiles marked to render, by kind: content, banded, opaque, bare.
    pub tiles: [u32; KINDS],
    /// Frames with a list that went by the 2D path, and the last reason.
    pub skipped: u32,
    /// The last reason one went by the 2D path.
    pub why: Option<Why>,
    /// Those frames counted by reason (`Why as usize`; R571: a list frame
    /// by the 2D path costs 15-40 ms of CPU and 12-17 ms of the engine on
    /// the X51v where a composed one costs 0.5 ms, run os-0010, so the
    /// run's log names which reasons cost how many).
    pub by: [u16; Why::COUNT],
    /// Where the rows' CPU time goes, in the counter's ticks (R813): the
    /// keys (what changed), the drawing, the classes, the ring's store, the
    /// backdrop's rows copied; the whole compose, those within it counted
    /// again; of it the objects placed and their tiles marked; then, not
    /// in it, the frame handed to the 2D engine and the scene's lists made
    /// ready (R817).
    pub spent: [u32; SPENT],
    /// The backdrop's rows copied into its textures.
    pub backs: u32,
    /// The last moving list that went by 2D for its rows ([`Why::Cold`]):
    /// how many weren't in the ring, of how many, the window's first
    /// content row and the first of them missing.
    pub cold: [i32; 4],
    /// Where [`Graphics::rows_warm`] last ended (0: all in; `warm_pass`).
    pub warm_end: u8,
    /// Frames made while the last one rendered (R824), and those of them
    /// then handed in as made.
    pub aheads: [u32; 2],
    /// How many looks for one ended in each way (0: made; else why not,
    /// `compose_ahead`).
    pub ahead_whys: [u32; 11],
}

impl Stats {
    fn spend(&mut self, by: &[u32]) {
        for (s, &v) in self.spent.iter_mut().zip(by) {
            *s = s.wrapping_add(v);
        }
    }
}

/// The compose's state, kept in the program's [`crate::ThreeD`].
pub(crate) struct State {
    pub(crate) client: Option<ClientId>,
    pub(crate) ring: Option<Handle>,
    /// The list's edges as last faded ([`Frame::fades`]).
    fades: [Option<(Rect, u32)>; 2],
    /// The backdrop's block, and the floor picture (place, generation)
    /// and area it was copied from.
    back: Option<(Handle, (usize, u32), Rect)>,
    /// The lit backdrop's (R536), as [`Self::back`], while a list has had
    /// Aero glass.
    lit: Option<(Handle, (usize, u32), Rect)>,
    /// The overlay's block (R420), and the key and box (tiles, in the
    /// area's co-ordinates) it holds drawn.
    over: Option<(Handle, Option<(u64, Rect)>)>,
    /// The last frame composed: its area, and its bare tiles (a bit a
    /// column) each tile row.
    last: Option<(Rect, [u64; TILE_ROWS])>,
    /// The last frame's tile kinds ([`Graphics::check_compose`], R471).
    kinds: Kinds,
    /// The tile row the next check starts at.
    check_row: u16,
    /// The scene's slot layout (R592), the selection set for it.
    layout: Layout,
    /// What the scene's layers were last placed for: the same again, only
    /// the rows they read move ([`r3d::Renderer::slide`]).
    placed: Option<(Rect, Texture, Texture, Layout)>,
    /// The ring's rows the last composed frame reads (its first row's
    /// content co-ordinate, its height): the render in flight samples
    /// these, so [`Graphics::rows_ahead`] draws none of them until it ends.
    inflight: Option<(i32, u16)>,
    /// The rows waiting in the program's RAM for the ring ([`STAGE_ROWS`]):
    /// the first's content co-ordinate, how many.
    staged: Option<(i32, u16)>,
    /// The kept rows of a frame composed ahead (R824), for the ring once
    /// the render in flight ends: the first's content co-ordinate, how many,
    /// their first column and width.
    landing: Option<(i32, u16, u16, u16)>,
    /// The last frame looked at had something large over its list.
    covered: bool,
    /// The frame composed while the last one rendered (R824).
    ahead: Option<Ahead>,
    /// When the service next wants polling (the last `Step::Wait`): rows
    /// drawn ahead of a copy stop short of it, so it starts on time.
    pub(crate) wake: Option<u32>,
    /// One strip's time drawn ahead, us (the next strip's estimate).
    strip_us: u32,
    /// The program calls [`Graphics::rows_warm`] in its idle passes, so a
    /// list new to the ring may wait for it ([`Why::Cold`]).
    warms: bool,
    /// Where the last list frame's list stood: its offset, its window's top
    /// and height (0: none yet).
    at: (i32, u16, u16),
    /// What the rows' RAM holds the keys of: the frame's stamp, the first
    /// content row, how many ([`Graphics::keys_of`]).
    keyed: Option<((usize, u32, usize), i32, u16)>,
    pub(crate) stats: Stats,
    /// The free-running counter [`Stats::spent`] is in (none: 0).
    pub(crate) ticks: fn() -> u32,
}

/// The render in flight looked at by work that runs past its end
/// ([`r3d::Renderer::glance`]).
fn glance<B: RegisterBus, C: r3d::Clock>(
    scene: &mut Option<crate::Scene>,
    regs: &mut B,
    clock: &mut C,
) {
    if let Some(s) = scene.as_mut().filter(|s| s.live) {
        s.r.glance(regs, clock);
    }
}

impl State {
    pub(crate) const NEW: Self = Self {
        client: None,
        ring: None,
        back: None,
        lit: None,
        over: None,
        last: None,
        kinds: [[0; 3]; TILE_ROWS],
        check_row: 0,
        layout: Layout::NARROW,
        placed: None,
        fades: [None; 2],
        inflight: None,
        staged: None,
        landing: None,
        covered: false,
        ahead: None,
        wake: None,
        strip_us: 0,
        warms: false,
        at: (0, 0, 0),
        keyed: None,
        stats: Stats {
            frames: 0,
            rows: 0,
            tiles: [0; KINDS],
            skipped: 0,
            why: None,
            by: [0; Why::COUNT],
            spent: [0; SPENT],
            backs: 0,
            cold: [0; 4],
            warm_end: 0,
            aheads: [0; 2],
            ahead_whys: [0; 11],
        },
        ticks: || 0,
    };
}

/// A frame composed while the last one rendered (R824): what it was made
/// of, so it is handed in as made only while all of it still holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ahead {
    stamp: (usize, u32, usize),
    damage: u64,
    floor: ((usize, u32), Option<usize>),
    area: Rect,
}

/// The frame's damage as one number.
fn damage_of(frame: &Frame) -> u64 {
    frame.dirty().iter().fold(1, |h: u64, d| {
        let r = u64::from(d.x) | u64::from(d.y) << 16 | u64::from(d.w) << 32 | u64::from(d.h) << 48;
        (h ^ r).wrapping_mul(0x0000_0100_0000_01B3).rotate_left(23)
    })
}

/// The frame's overlay in `area`: its key and its box in whole tiles (the
/// area's co-ordinates).
fn over_box(frame: &Frame, area: Rect) -> Option<(u64, Rect)> {
    over_key(frame, area).map(|(k, b)| {
        let (x0, y0) = ((b.x - area.x) & !7, (b.y - area.y) & !15);
        let x1 = (b.right() - area.x).next_multiple_of(8).min(area.w);
        let y1 = (b.bottom() - area.y).next_multiple_of(16).min(area.h);
        (k, Rect::new(x0, y0, x1 - x0, y1 - y0))
    })
}

/// The area of `win` the 3D core composes: its top left rounded in to
/// the screen's 4-pixel grid (the core's dither starts at the target's
/// first pixel; the 2D frame's at the screen's), sized down to whole 8 x
/// 16 tiles and at most the ring's rows. `None` if no tile fits.
#[must_use]
pub fn area_of(win: Rect) -> Option<Rect> {
    let x = win.x.next_multiple_of(4);
    let y = win.y.next_multiple_of(4);
    let w = (win.right().saturating_sub(x) & !7).min(MAX_W as u16);
    let h = (win.bottom().saturating_sub(y) & !15).min(RING_ROWS as u16);
    (w > 0 && h > 0).then(|| Rect::new(x, y, w, h))
}

/// Whether `frame`'s list can be composed by the 3D core, read from the
/// frame alone (no GPU): its window, offset and area, or why not. The
/// floor must be the backdrop picture over the whole area, and nothing
/// drawn before the list may draw inside the area (it would be under the
/// backdrop). What is drawn after it there is its overlay (R420,
/// [`Frame::over_cmds`]), composed over the rows by the core, when it only
/// draws over what is there (text and pictures): a fill or gradient sets
/// its pixels to itself over the floor (the look's rule), which a layer
/// laid over the rows can't (the 2D path then, `Covered`).
pub fn eligible(frame: &Frame) -> Result<(Rect, i32, Rect), Why> {
    let (win, offset) = frame.moving().ok_or(Why::NoList)?;
    let area = area_of(win).ok_or(Why::Small)?;
    // The backdrop picture over the whole area, or no floor at all: the
    // wallpaper itself behind the window (Settings' Wallpaper page, run
    // os-0012), read where the 2D paths read it
    // (`Mbx2dRenderer::wallpaper_floor`).
    let wall = frame.floor().is_none() && !frame.floor_picture();
    if !wall
        && (!frame.floor_picture()
            || !frame
                .floor()
                .is_some_and(|(r, _, _)| r.intersect(&area) == area))
    {
        return Err(Why::Floor);
    }
    let mut clip = NO_CLIP;
    let mut dimmed = false;
    for c in frame.cmds() {
        match *c {
            // The list and its overlay: composed.
            Cmd::Moving { .. } => break,
            Cmd::Clip { r } => clip = r,
            // One see-through fill over the whole area under the list: a
            // dim, laid on the list's bare pixels ([`dim_under`])
            Cmd::Fill { r, color } if !dimmed && dim_of(r, color, clip, area).is_some() => {
                dimmed = true;
            }
            _ => {
                if !c.bounds(frame).intersect(&clip).intersect(&area).is_empty() {
                    return Err(Why::Covered);
                }
            }
        }
    }
    // Fills and panels over the list (a toast, R757) set their pixels over
    // the window's floor: the overlay draws them so, opaque, where there
    // is a floor; over the wallpaper itself, the 2D path.
    let floor = frame.floor().is_some();
    // A tint blends with what is there, which the overlay has only where its
    // own pane is under it (a toast's row on its glass, R487).
    let mut pane = Rect::default();
    let mut over_ok = true;
    frame.over_cmds(area, &mut |c, cut| {
        if let Cmd::Panel { r, .. } = *c {
            pane = r.intersect(&cut);
        }
        over_ok &= match c {
            Cmd::Tint { r, .. } => {
                let r = r.intersect(&cut);
                floor && r.intersect(&pane) == r
            }
            Cmd::Text { .. } | Cmd::Image { .. } | Cmd::Pic { .. } | Cmd::Cover { .. } => true,
            Cmd::Fill { .. } | Cmd::HGradient { .. } | Cmd::Panel { .. } => floor,
            _ => false,
        };
    });
    if !over_ok {
        return Err(Why::Covered);
    }
    Ok((win, offset, area))
}

/// Each tile row's columns all opaque, all clear, and each row one
/// colour (a bit an 8-pixel column).
type Kinds = [[u64; 3]; TILE_ROWS];

/// Tile rows one [`Graphics::check_compose`] reads (96 screen rows: ~12
/// ms of CPU on the X51v, so a drag keeps moving while it is checked).
pub const CHECK_TILE_ROWS: u16 = 6;
/// Tiles a check names.
pub const CHECK_NAMED: usize = 4;

/// One tile a check found unlike the CPU's reference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WrongTile {
    /// The tile's column (8 pixels, in the area).
    pub tx: u16,
    /// The tile's row (16 pixels, in the area).
    pub ty: u16,
    /// Its kind as composed: 0 content, 1 banded, 2 opaque, 3 bare.
    pub kind: u8,
    /// Its pixels off (of 128).
    pub off: u8,
    /// One such pixel on screen (`0x00RRGGBB`).
    pub screen: u32,
    /// That pixel in the reference.
    pub want: u32,
}

/// What a [`Graphics::check_compose`] found (R471).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// The area composed.
    pub area: Rect,
    /// The screen rows read (from, to).
    pub rows: (u16, u16),
    /// Tiles read.
    pub tiles: u16,
    /// Tiles unlike the reference.
    pub wrong: u16,
    /// The first [`CHECK_NAMED`] wrong tiles.
    pub named: [WrongTile; CHECK_NAMED],
}

/// An RGB565 pixel widened to `0x00RRGGBB` (the top bits repeated).
const fn wide565(p: u16) -> u32 {
    let (r, g, b) = ((p >> 11) as u32, (p >> 5 & 63) as u32, (p & 31) as u32);
    (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | (b << 3 | b >> 2)
}

/// `src` (straight alpha) over `dst` (`0x00RRGGBB`), as the core blends.
const fn over_px(src: u32, dst: u32) -> u32 {
    let a = src >> 24;
    let mut out = 0;
    let mut s = 0;
    while s < 24 {
        let (x, y) = ((src >> s) & 0xFF, (dst >> s) & 0xFF);
        out |= ((x * a + y * (255 - a)) / 255) << s;
        s += 8;
    }
    out
}

/// Whether two `0x00RRGGBB` pixels are far apart: past the dither and the
/// blend's rounding (a step of RGB565 is 8; a missing sheet is 100 or
/// more).
const fn far(a: u32, b: u32) -> bool {
    let mut s = 0;
    while s < 24 {
        if ((a >> s) & 0xFF).abs_diff((b >> s) & 0xFF) > 40 {
            return true;
        }
        s += 8;
    }
    false
}

/// Tile column `tx`'s kind from its tile row's [`Kinds`].
const fn kind(k: &[u64; 3], tx: usize) -> u8 {
    let bit = 1 << tx;
    if k[0] & bit != 0 {
        OPAQUE
    } else if k[1] & bit != 0 {
        BARE
    } else if k[2] & bit != 0 {
        BANDED
    } else {
        CONTENT
    }
}

/// A tile row's columns of each kind ([`kind`]'s rule), a bit a column.
fn kind_masks(k: &[u64; 3]) -> [u64; r3d::KINDS] {
    let mut m = [0; r3d::KINDS];
    m[usize::from(OPAQUE)] = k[0];
    m[usize::from(BARE)] = k[1] & !k[0];
    m[usize::from(BANDED)] = k[2] & !k[1] & !k[0];
    m[usize::from(CONTENT)] = !(k[0] | k[1] | k[2]);
    m
}

/// A tile row's kinds as the renderer takes them: bit 0 of each column's,
/// then bit 1.
fn kind_planes(k: &[u64; 3]) -> [u64; 2] {
    let mut planes = [0; 2];
    for (v, m) in kind_masks(k).into_iter().enumerate() {
        for (b, p) in planes.iter_mut().enumerate() {
            if v >> b & 1 != 0 {
                *p |= m;
            }
        }
    }
    planes
}

/// A list's row at a screen row, for the backdrop under it.
type RowOf<'a> = &'a dyn Fn(usize) -> Option<u16>;

/// The frame's list drawn alone into `strip` (rows of [`MAX_W`], the
/// screen's rows from `y0`) by the CPU renderer: the rows' own pixels; or,
/// with `over` (its box on the screen), its overlay alone (R420).
#[inline(never)]
/// `color` (ARGB) when a fill of it over `r` covers the whole `area`
/// inside `clip` and is see-through (neither clear nor opaque): a dim.
fn dim_of(r: Rect, color: u32, clip: Rect, area: Rect) -> Option<u32> {
    let a = color >> 24;
    (a > 0 && a < 0xFF && r.intersect(&clip).intersect(&area) == area).then_some(color)
}

/// K9 (os-0037 on the X51v: Music's Songs list refused as covered, its
/// drags 20-22 fps, ~19 ms of 2D engine and ~22 ms of CPU a frame): the
/// see-through fill under the list over its whole area (Music's black
/// glass, A2: the wallpaper dimmed), 0 if none. The 2D path blends a
/// see-through fill in a window over the window's floor picture, not over
/// what was drawn before it: the dim shows only where the list draws
/// nothing; its rows' see-through pixels lie over the floor undimmed. So
/// the compose lays the dim on the strip's bare pixels alone
/// ([`lay_dim`]) and keeps the floor's copy as it is: the same pixels,
/// the rows still the floor's to move over (cached in the ring).
#[must_use]
pub fn dim_under(frame: &Frame, area: Rect) -> u32 {
    let mut clip = NO_CLIP;
    for c in frame.cmds() {
        match *c {
            Cmd::Moving { .. } => break,
            Cmd::Clip { r } => clip = r,
            Cmd::Fill { r, color } => {
                if let Some(d) = dim_of(r, color, clip, area) {
                    return d;
                }
            }
            _ => {}
        }
    }
    0
}

/// The strip's bare pixels (clear) given `dim` (0: none).
pub(crate) fn lay_dim(strip: &mut [u32], dim: u32) {
    if dim != 0 {
        for p in strip.iter_mut().filter(|p| **p >> 24 == 0) {
            *p = dim;
        }
    }
}

pub(crate) fn draw_strip(
    strip: &mut [u32],
    pics: Option<&'static rp_draw::pics::Pics<'static>>,
    frame: &Frame,
    y0: u32,
    over: Option<(Rect, Option<RowOf<'_>>)>,
) -> Result<(), Why> {
    let rows = (strip.len() / MAX_W) as u32;
    let layer = Layer::new(strip, MAX_W as u32, rows, MAX_W)
        .ok_or(Why::RoomStrip)?
        .at_row(y0);
    let mut none: [u8; 0] = [];
    let mut cpu = CpuRenderer::new(layer, &mut none, 0, PlaneFormat::Argb8888);
    if let Some(p) = pics {
        cpu.set_pics(p);
    }
    let r = rp_gfx::Rect::new(0, y0, MAX_W as u32, rows);
    match over {
        Some((b, floor)) => {
            cpu.set_floor_reader(floor);
            cpu.draw_over(frame, r, b);
        }
        None => {
            cpu.draw_moving(frame, r);
        }
    }
    Ok(())
}

/// The overlay's part in a frame ([`Graphics::overlay`]).
struct Over {
    /// Its texture and box (whole tiles, the area's co-ordinates).
    tex: Option<(Texture, Rect)>,
    /// Tiles to render again for it (the area's co-ordinates).
    redo: Option<Rect>,
}

/// The key of content row `row` among the rows kept in RAM for the ring.
fn staged_key(w: &[u32], staged: Option<(i32, u16)>, row: i32) -> Option<u64> {
    let (first, n) = staged?;
    let j = usize::try_from(row - first).ok()?;
    (j < usize::from(n)).then(|| key_at(&w[STAGE_KEYS..], j))
}

/// A row's 8-pixel columns: all opaque, all clear, and one colour with
/// the other column of its pair (the band objects are 16 pixels wide; an
/// odd last column alone), a bit a column each.
#[inline(never)]
fn classes(px: &[u32]) -> [u64; 4] {
    let mut m = [0u64; 4];
    for (c, p) in px.as_chunks::<8>().0.iter().enumerate() {
        let (mut and, mut or) = (!0u32, 0u32);
        for &v in p {
            and &= v;
            or |= v;
        }
        let bit = 1 << c;
        m[0] |= if and >> 24 == 0xFF { bit } else { 0 };
        m[1] |= if or >> 24 == 0 { bit } else { 0 };
    }
    // One colour a band (16 pixels, and 32 for the wide layout, R592),
    // its columns' bits set; a short last band alone.
    for (s, px_band) in [(2, 16), (3, 32)] {
        let per = px_band / 8;
        for (c, p) in px.chunks(px_band).enumerate() {
            if p.iter().all(|&v| v == p[0]) {
                m[s] |= ((1u64 << p.len().div_ceil(8)) - 1) << (per * c);
            }
        }
    }
    m
}

/// One piece of the lit backdrop under an Aero panel of the list
/// ([`lit_pieces`]): screen rows `y0..y1`, its left and right edges at row
/// `y0`'s top, and how far each moves in a row (the left by `slope`, the
/// right by its opposite: a corner's cut). A cut's edges lie half a pixel
/// further out, so they pass between pixel centres (no pixel on an edge,
/// whatever the core does with one) and both sides are cut alike.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    y0: i16,
    y1: i16,
    left: i16,
    right: i16,
    slope: i16,
}

impl Piece {
    /// Whether the piece covers pixel `(x, y)` of the screen, as the core
    /// fills it (the pixel's centre inside).
    #[must_use]
    pub const fn covers(&self, x: i32, y: i32) -> bool {
        let (y0, slope) = (self.y0 as i32, self.slope as i32);
        if y < y0 || y >= self.y1 as i32 {
            return false;
        }
        // Twice the edges at the row's centre (a cut's half a pixel out).
        let d = slope * (2 * (y - y0) + 1) - (slope != 0) as i32;
        2 * x + 1 >= 2 * self.left as i32 + d && 2 * x + 1 < 2 * self.right as i32 - d
    }

    /// The pixels of screen row `y` it covers: from, to (not itself).
    #[must_use]
    pub(crate) const fn span(&self, y: i32) -> Option<(i32, i32)> {
        let (y0, slope) = (self.y0 as i32, self.slope as i32);
        if y < y0 || y >= self.y1 as i32 {
            return None;
        }
        let d = slope * (2 * (y - y0) + 1) - (slope != 0) as i32;
        let (a, b) = (
            self.left as i32 + d.div_euclid(2),
            self.right as i32 - (d + 1).div_euclid(2),
        );
        if a < b { Some((a, b)) } else { None }
    }

    /// Its first row and the row after its last, and whether its sides
    /// are straight (a body) or cut (a corner's piece).
    #[must_use]
    pub(crate) const fn rows(&self) -> (i32, i32, bool) {
        (self.y0 as i32, self.y1 as i32, self.slope == 0)
    }

    /// Rows `y.0..y.1`, its edges at the top and their slope (tests).
    #[cfg(test)]
    pub(crate) const fn of(y: (i16, i16), x: (i16, i16), slope: i16) -> Self {
        Self {
            y0: y.0,
            y1: y.1,
            left: x.0,
            right: x.1,
            slope,
        }
    }

    /// The whole of `area` as a piece, for [`Self::slack`]: everything
    /// in a composed list's area is blended by the 3D core, so what is
    /// see-through over the plain backdrop too (a heading's letters
    /// between two glass cards) may be a step from the 2D path's (R538:
    /// `emu-apps`, the pages' Applications, 185 pixels, none past a step).
    #[must_use]
    pub const fn whole(area: Rect) -> Self {
        Self {
            y0: area.y as i16,
            y1: (area.y + area.h) as i16,
            left: area.x as i16,
            right: (area.x + area.w) as i16,
            slope: 0,
        }
    }

    /// Whether `r` meets the piece (its panel's sides, the cut's wide
    /// end).
    const fn meets(&self, r: Rect) -> bool {
        let d = self.slope as i32 * (self.y1 as i32 - self.y0 as i32);
        let (l, rt) = (self.left as i32, self.right as i32);
        let (l, rt) = (
            if d < 0 { l + d } else { l },
            if d < 0 { rt - d } else { rt },
        );
        (r.y as i32) < self.y1 as i32
            && r.y as i32 + r.h as i32 > self.y0 as i32
            && (r.x as i32) < rt
            && r.x as i32 + r.w as i32 > l
    }

    /// How far pixel `(x, y)` of a composed frame may be from the 2D
    /// path's own frame because of this piece: 0 not at all (the piece
    /// isn't there), 1 a step of RGB565 (under the piece: the same lit
    /// texel under the same glass, blended and dithered by the 3D core,
    /// not the 2D engine), 2 anything (in a cut's rows, as far in from the
    /// panel's side as the cut goes: the curve's few pixels the line
    /// lights or leaves, C110). For a check that holds a composed frame
    /// to the 2D model's picture (`cargo xtask emu-apps`).
    #[must_use]
    pub const fn slack(&self, x: i32, y: i32) -> u8 {
        if y < self.y0 as i32 || y >= self.y1 as i32 {
            return 0;
        }
        let d = self.slope as i32 * (self.y1 as i32 - self.y0 as i32);
        let (l, r) = (self.left as i32, self.right as i32);
        // The panel's sides: the cut's wide end.
        let (l, r) = (if d < 0 { l + d } else { l }, if d < 0 { r - d } else { r });
        let cut = if d < 0 { -d } else { d };
        if x < l || x >= r {
            0
        } else if x < l + cut || x >= r - cut {
            2
        } else {
            1
        }
    }

    /// Its quad of `tex` (the lit backdrop: a texel a pixel of `area`, the
    /// screen's row `y` at its row `y mod 512`, [`store_back`]).
    fn draw(&self, area: Rect, tex: Texture) -> Draw {
        let texel = UV_ONE / RING as i32;
        let (ax, ay) = (i32::from(area.x), i32::from(area.y));
        let d = self.slope * (self.y1 - self.y0);
        let at = [
            (self.left, self.y0),
            (self.right, self.y0),
            (self.right - d, self.y1),
            (self.left + d, self.y1),
        ]
        .map(|(x, y)| (i32::from(x) - ax, i32::from(y) - ay));
        // In sub-pixels: a cut's edges half a pixel out (left, right,
        // right, left).
        let out = if self.slope == 0 { 0 } else { r3d::SUB / 2 };
        let xs = [-out, out, out, -out];
        let mut k = 0;
        let at = at.map(|(x, y)| {
            k += 1;
            (x * r3d::SUB + xs[k - 1], y * r3d::SUB)
        });
        let mut q = Draw::rect(
            0,
            0,
            0,
            0,
            Paint::Texture {
                tex,
                uv: at.map(|(x, y)| (x * texel / r3d::SUB, y * texel / r3d::SUB + back_v(area))),
                tint: 0xFFFF_FFFF,
            },
        );
        for (c, (x, y)) in q.corners.iter_mut().zip(at) {
            (c.x, c.y) = (x, y);
        }
        q
    }
}

/// The lit backdrop's pieces for `frame`'s list in `area` (R536): for
/// each Aero panel of the list (`PanelArt::frost`) not on another the panel's shape as
/// three quads (its top rows cut at the corners, its body, its bottom
/// rows), clipped to the area's rows, into `out`. `Err(Why::Glass)` if a
/// panel crosses the area's sides (the 2D path draws the rest of the
/// window, and a quad cut by a side isn't one) or the pieces outnumber
/// `out`; or if something of the list over a lit piece starts from the
/// plain backdrop, where the lit piece would lie under it here (R538): a
/// panel that isn't Aero (a gel), or a see-through fill or gradient, not
/// wholly on a panel's glass (`rp_draw::on_glass`: wholly on it the 2D path reads
/// the lit copy under it too, Contacts' dividers and the pages' letter
/// tiles; across its edge or a corner square, the plain one).
pub fn lit_pieces(frame: &Frame, area: Rect, out: &mut [Piece; LITS]) -> Result<usize, Why> {
    lit_pieces_why(frame, area, out).map_err(|_| Why::Glass)
}

/// What refused a list's glass ([`lit_pieces`]'s [`Why::Glass`]), named
/// for a test or a log: the kind and its rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassWhy {
    /// A gel, fill or gradient starting from the plain backdrop over a
    /// lit piece.
    Plain(Rect),
    /// An Aero panel cut by the area's sides.
    Side(Rect),
    /// More pieces than the slots.
    Slots,
}

/// [`lit_pieces`] saying what refused.
pub fn lit_pieces_why(
    frame: &Frame,
    area: Rect,
    out: &mut [Piece; LITS],
) -> Result<usize, GlassWhy> {
    let (top, bottom) = (i32::from(area.y), i32::from(area.bottom()));
    let (mut n, mut inside) = (0, false);
    for c in frame.cmds() {
        // What starts from the plain backdrop, over a piece so far.
        let plain = match *c {
            Cmd::Fill { r, color } if color >> 24 != 0xFF => {
                (!rp_draw::on_glass(frame, c, r)).then_some(r)
            }
            Cmd::HGradient { r, left, right } if (left & right) >> 24 != 0xFF => {
                (!rp_draw::on_glass(frame, c, r)).then_some(r)
            }
            // A gel wholly on glass reads the lit glass, as the 2D path
            // draws it (R702: Wireless's buttons on its cards).
            Cmd::Panel { r, art, .. } if !art.frost => {
                (!rp_draw::on_glass(frame, c, r)).then_some(r)
            }
            _ => None,
        };
        // (an empty one draws nothing: a slider's fill at 0, R702)
        if let Some(r) = plain.filter(|r| inside && !r.is_empty())
            && out[..n].iter().any(|p| p.meets(r))
        {
            return Err(GlassWhy::Plain(r));
        }
        match *c {
            Cmd::Moving { .. } if !inside => inside = true,
            Cmd::Moving { .. } | Cmd::Clip { .. } if inside => break,
            Cmd::Panel {
                r,
                art,
                cut: above,
                left,
            } if inside
                && art.frost
                && r.w >= 2 * art.radius + 2
                && r.h >= 2 * art.radius + 2
                && !r.intersect(&area).is_empty()
                // (glass wholly on glass, a key on its card (R722): the
                // card's own pieces are lit under it already, and three
                // more each took Tasks' REPEAT page past the slots)
                && !rp_draw::on_glass(frame, c, r) =>
            {
                if left > 0 || r.x < area.x || r.right() > area.right() {
                    return Err(GlassWhy::Side(r));
                }
                // (the 2D engine's line too: `rp_draw::corner_line`)
                let a = i32::from(rp_draw::corner_line(art.radius));
                let (x0, x1) = (i32::from(r.x), i32::from(r.right()));
                // A panel cut by the screen's top (R540): its pieces where
                // the whole panel's would be, the area cutting the rest.
                let (y0, y1) = (i32::from(r.y) - i32::from(above), i32::from(r.bottom()));
                for (from, to, left, slope) in [
                    (y0, y0 + a, x0 + a, -1),
                    (y0 + a, y1 - a, x0, 0),
                    (y1 - a, y1, x0, 1),
                ] {
                    let (f, t) = (from.max(top), to.min(bottom));
                    if f >= t {
                        continue;
                    }
                    let Some(p) = out.get_mut(n) else {
                        return Err(GlassWhy::Slots);
                    };
                    // Its edges where the area cuts it.
                    let moved = slope * (f - from);
                    *p = Piece {
                        y0: f as i16,
                        y1: t as i16,
                        left: (left + moved) as i16,
                        right: (x0 + x1 - left - moved) as i16,
                        slope: slope as i16,
                    };
                    n += 1;
                }
            }
            _ => {}
        }
    }
    Ok(n)
}

/// `v` into `w[at]` (low) and `w[at + 1]` (high).
/// A dim's part in each row's key (a new dim draws the rows again).
pub(crate) fn salt_of(dim: u32) -> u64 {
    u64::from(dim).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

pub(crate) fn put64(w: &mut [u32], at: usize, v: u64) {
    w[at] = v as u32;
    w[at + 1] = (v >> 32) as u32;
}

/// A ring row's key: `(low, high)` words, 0 never a real one.
pub(crate) fn key_at(w: &[u32], i: usize) -> u64 {
    u64::from(w[2 * i + 1]) << 32 | u64::from(w[2 * i])
}

/// A whole-area quad over `tex`: `u` its U at the left and right, `v0`
/// its V at the top, one texel a pixel down.
fn layer(w: u16, h: u16, tex: Texture, u: (i32, i32), v0: i32) -> Draw {
    let v1 = v0 + i32::from(h) * (UV_ONE / RING as i32);
    Draw::rect(
        0,
        0,
        i32::from(w),
        i32::from(h),
        Paint::Texture {
            tex,
            uv: [(u.0, v0), (u.1, v0), (u.1, v1), (u.0, v1)],
            tint: 0xFFFF_FFFF,
        },
    )
}

/// `d` moved `(x, y)` pixels.
fn moved(mut d: Draw, x: i32, y: i32) -> Draw {
    for p in &mut d.corners {
        p.x += x * r3d::SUB;
        p.y += y * r3d::SUB;
    }
    d
}

/// The fade over `r` of the list in `area` ([`Cmd::Fade`], `up` its top
/// edge's), the part of it in there: the backdrop `back`, darkened as the
/// page's black glass `dim` does, its alpha by the row
/// ([`rp_draw::fade_alpha`] at the rows' middles).
fn fade(area: Rect, back: Texture, r: Rect, dim: u32, up: bool) -> Draw {
    let t = UV_ONE / RING as i32;
    let c = r.intersect(&area);
    let (x0, y0) = (i32::from(c.x - area.x), i32::from(c.y - area.y));
    let (x1, y1) = (x0 + i32::from(c.w), y0 + i32::from(c.h));
    let (v0, v1) = (back_v(area) + y0 * t, back_v(area) + y1 * t);
    let lit = (255 - (dim >> 24)) * 0x0001_0101;
    let at = |y: u16| {
        let k = if up { r.bottom() - y } else { y - r.y };
        lit | (u32::from(k.min(FADE_H)) * 255 / u32::from(FADE_H)) << 24
    };
    let (top, foot) = (at(c.y), at(c.bottom()));
    Draw::rect(
        x0,
        y0,
        i32::from(c.w),
        i32::from(c.h),
        Paint::Projected {
            tex: back,
            uv: [(x0 * t, v0), (x1 * t, v0), (x1 * t, v1), (x0 * t, v1)],
            tints: [top, top, foot, foot],
            rhw: [1f32.to_bits(); 4],
        },
    )
    .over()
}

/// The backdrop texture's V at `area`'s top: the screen's row `y` is at
/// its row `y mod 512`, wrapped as the ring's are.
fn back_v(area: Rect) -> i32 {
    i32::from(area.y) % RING as i32 * (UV_ONE / RING as i32)
}

/// The rows of `area` a backdrop texture holding `held` (of the same floor)
/// lacks: above it and below it, each from an even row to an even one; and
/// the rows it holds after them, as a rectangle.
fn back_lacks(held: Option<Rect>, area: Rect) -> ([(u16, u16); 2], Rect) {
    let (top, end) = (area.y & !1, area.bottom().next_multiple_of(2));
    let whole = Rect::new(area.x, top, area.w, end - top);
    match held {
        Some(a) if (a.x, a.w) == (area.x, area.w) && a.y <= end && a.bottom() >= top => {
            let lacks = [(top, a.y.max(top)), (a.bottom().min(end), end)];
            let both = a.union(&whole);
            // (past its 512 rows the new ones lie over the old)
            let now = if u32::from(both.h) <= RING {
                both
            } else {
                whole
            };
            (lacks, now)
        }
        _ => ([(top, end), (end, end)], whole),
    }
}

/// The part of `area` a backdrop texture holding `held` (of the same floor)
/// is brought to next while nothing moves: [`BACK_SLICE`] rows more than it
/// has from `area`'s top. One holding none of `area`'s top starts there.
fn back_slice(held: Option<Rect>, area: Rect) -> Rect {
    let top = area.y & !1;
    let has = held
        .filter(|a| (a.x, a.w) == (area.x, area.w) && a.y <= top && a.bottom() >= top)
        .map_or(0, |a| a.bottom() - top);
    let h = (has + BACK_SLICE).min(area.bottom() - top);
    Rect::new(area.x, top, area.w, h)
}

/// Rows of the backdrop copied a pass while nothing moves: ~4 ms on the
/// X51v (124 us a row read out of the 2700G), as the rows' own share is.
const BACK_SLICE: u16 = 32;

/// Copies rows `y0..y1` (both even) of the floor picture's columns `area`
/// has (RGB565 at `at`, the screen's layout) into the backdrop texture `t`
/// (side 512), twiddled, row `y` at its row `y mod 512`: two rows at a
/// time, each 2 x 2 block two words (texels `(x, y)`, `(x, y + 1)`,
/// `(x + 1, y)`, `(x + 1, y + 1)`).
///
/// By the screen's rows, not the area's (R813): a list's window grows as a
/// drag starts (its large title folding: Music's 376 rows to 416), and
/// the whole backdrop read again out of the 2700G at its 12 MB/s was ~60 ms
/// in the drag's first frame on the X51v (84 ms of CPU, today-0100). Rule
/// 0: a compositor of the textbook (DWM, hwui) makes a layer again when its
/// size changes; here only the rows new to it are read.
fn store_back<M: LocalMem>(mem: &mut M, t: &Texture, at: usize, area: Rect, (y0, y1): (u16, u16)) {
    let stride = 2 * MAX_W;
    let w = usize::from(area.w);
    for y in (usize::from(y0)..usize::from(y1)).step_by(2) {
        let row = |k: usize| at + (y + k) * stride + 2 * usize::from(area.x);
        for x in (0..w).step_by(2) {
            let a = mem.load(row(0) + 2 * x).unwrap_or(0);
            let b = mem.load(row(1) + 2 * x).unwrap_or(0);
            let i = twiddle(x as u32, y as u32 % RING);
            mem.store(
                t.at as usize + 2 * i as usize,
                &[a & 0xFFFF | b << 16, a >> 16 | b & 0xFFFF_0000],
            );
        }
    }
    mem.sync();
}

impl<'a, R: RegisterBus, M: LocalMem> Graphics<'a, R, M> {
    /// Lends the 3D compose its RAM ([`WORDS`] words: the strip the rows
    /// are drawn into, the ring rows' keys and classes), with the 3D state
    /// lent at [`Self::new`]. `false` (nothing lent) if too short.
    pub fn lend_rows(&mut self, words: &'a mut [u32]) -> bool {
        if words.len() < WORDS {
            return false;
        }
        // No ring row holds anything yet (0 is no key).
        words[KEYS..NOW].fill(0);
        // The scene's room, made now where the stack is shallow.
        if self.three_d.as_deref().is_some_and(|t| t.scene.is_none()) && self.scene_room().is_err()
        {
            return false;
        }
        self.rows = Some(words);
        true
    }

    /// The open scene's area when it is a client's (the carousel's), not
    /// the compose's own: what the screen recorder names (R576), since a
    /// replay composes the lists itself and must only know when a client
    /// holds the 3D core (the compose then yields, as here).
    #[must_use]
    pub fn client_scene_area(&self) -> Option<(u16, u16, u16, u16)> {
        let mine = self
            .three_d
            .as_deref()
            .and_then(|t| t.compose.client)
            .map(|c| c.0);
        self.open()
            .filter(|s| Some(s.owner) != mine)
            .map(|s| (s.x, s.y, s.w, s.h))
    }

    /// The counter the rows' time is told in ([`Stats::spent`]).
    pub fn set_row_ticks(&mut self, ticks: fn() -> u32) {
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.ticks = ticks;
        }
    }

    pub(crate) fn row_ticks(&self) -> fn() -> u32 {
        self.three_d.as_deref().map_or(|| 0, |t| t.compose.ticks)
    }

    /// Part `k` of a frame handed in took since `t0` (R817: the 2D
    /// engine's share of it, the scene's lists made ready).
    pub(crate) fn part_took(&mut self, k: usize, t0: u32) {
        let now = self.row_ticks()();
        if let Some(t) = self.three_d.as_deref_mut() {
            let s = &mut t.compose.stats.spent[k];
            *s = s.wrapping_add(now.wrapping_sub(t0));
        }
    }

    /// What the 3D compose has done (`None`: no 3D state lent).
    #[must_use]
    pub fn compose_stats(&self) -> Option<Stats> {
        self.three_d.as_deref().map(|t| t.compose.stats)
    }

    /// R471's device check (run today-0013: Notes' sheets vanished as a drag
    /// moved them, on the 3D-composed path only; the host model draws them
    /// right): the screen on display read back over the area the 3D core
    /// composed for `frame` (the frame last given to [`Self::frame_moving`],
    /// shown and nothing queued), a band of [`CHECK_TILE_ROWS`] tile rows a
    /// call (the next band the next call), against the CPU's reference: the
    /// list's rows drawn alone (as the ring has them) over the backdrop
    /// picture. The reason when that frame wasn't composed, or something is
    /// under way. Its tiles unlike the reference name their kind: the first
    /// fact the device gives.
    ///
    /// # Errors
    /// Why it can't be checked now.
    pub fn check_compose(&mut self, frame: &Frame) -> Result<Check, &'static str> {
        if self.busy() || self.job != crate::Job::None {
            return Err("busy");
        }
        let area = self
            .three_d
            .as_deref()
            .and_then(|t| t.compose.last)
            .ok_or("not composed")?
            .0;
        let (_, _, want_area) = eligible(frame).map_err(|_| "no list in it")?;
        if want_area != area {
            return Err("another area");
        }
        let (floor, lit) = self.floor_of(frame).ok_or("no floor")?;
        let floor = floor.0;
        let dim = dim_under(frame, area);
        // Under the list's Aero panels the lit backdrop, as composed
        // (R536).
        let mut pieces = [Piece::default(); LITS];
        let n = match lit {
            Some(_) => lit_pieces(frame, area, &mut pieces).map_err(|_| "its panels")?,
            None => 0,
        };
        let pieces = &pieces[..n];
        let front = self.two_d.front();
        let fades = frame.fades(area);
        let pics = self.two_d.pics();
        let rows_n = area.h / 16;
        let t = self.three_d.as_deref_mut().ok_or("no 3D")?;
        let first = if t.compose.check_row >= rows_n {
            0
        } else {
            t.compose.check_row
        };
        let last = (first + CHECK_TILE_ROWS).min(rows_n);
        t.compose.check_row = if last >= rows_n { 0 } else { last };
        let kinds = t.compose.kinds;
        // The overlay (R420, Contacts' letter strip) is composed over the
        // rows from its texture: the reference lays its texels on too (run
        // today-0016: all 10 tiles "unlike" were the strip's letters, the
        // screen right and the reference without them).
        let over = t.compose.over.and_then(|(h, drawn)| {
            let (_, b) = drawn?;
            let blk = t.blocks.get(usize::from(h.slot))?;
            (blk.generation == h.generation).then_some(())?;
            Some((blk.tex?, b))
        });
        let (_, mem) = self.two_d.parts();
        let w = self.rows.as_deref_mut().ok_or("no rows")?;
        let cols = usize::from(area.w / 8);
        let ax = usize::from(area.x);
        let px565 = |mem: &M, base: usize, x: usize, y: usize| {
            let at = base + 2 * (y * MAX_W + x);
            let word = mem.load(at & !3).unwrap_or(0);
            wide565(if at & 2 == 0 {
                word as u16
            } else {
                (word >> 16) as u16
            })
        };
        let mut out = Check {
            area,
            rows: (area.y + 16 * first, area.y + 16 * last),
            ..Check::default()
        };
        for ty in first..last {
            let y0 = u32::from(area.y + 16 * ty);
            draw_strip(&mut w[..STRIP], pics, frame, y0, None).map_err(|_| "its rows")?;
            lay_dim(&mut w[..STRIP], dim);
            for tx in 0..cols {
                let mut off = 0u8;
                let mut sample = (0, 0);
                for j in 0..16usize {
                    let y = y0 as usize + j;
                    for i in 0..8usize {
                        let x = ax + 8 * tx + i;
                        let under = match lit {
                            Some(l) if pieces.iter().any(|p| p.covers(x as i32, y as i32)) => l,
                            _ => floor,
                        };
                        let mut want = over_px(w[j * MAX_W + x], px565(mem, under, x, y));
                        let (rx, ry) = ((8 * tx + i) as u16, (y - usize::from(area.y)) as u16);
                        // Its edges faded into the page, under the overlay.
                        for (k, &(r, dim)) in fades
                            .iter()
                            .enumerate()
                            .filter_map(|(k, f)| f.as_ref().map(|f| (k, f)))
                        {
                            if r.contains_point(x as u16, y as u16) {
                                let y = y as u16;
                                let row = if k == 0 { r.bottom() - 1 - y } else { y - r.y };
                                let page = over_px(dim, px565(mem, floor, x, usize::from(y)));
                                want = over_px(page | rp_draw::fade_alpha(row) << 24, want);
                            }
                        }
                        if let Some((tex, b)) = over
                            && b.contains_point(rx, ry)
                        {
                            let at = tex.at as usize
                                + 4 * twiddle(u32::from(rx), u32::from(ry)) as usize;
                            want = over_px(mem.load(at).unwrap_or(0), want);
                        }
                        let got = px565(mem, front, x, y);
                        if far(got, want) {
                            if off == 0 {
                                sample = (got, want);
                            }
                            off += 1;
                        }
                    }
                }
                out.tiles += 1;
                // A quarter of the tile off: a fault, not an edge.
                if off >= 32 {
                    if usize::from(out.wrong) < CHECK_NAMED {
                        out.named[usize::from(out.wrong)] = WrongTile {
                            tx: tx as u16,
                            ty,
                            kind: kind(&kinds[usize::from(ty)], tx),
                            off,
                            screen: sample.0,
                            want: sample.1,
                        };
                    }
                    out.wrong += 1;
                }
            }
        }
        Ok(out)
    }

    /// [`Self::frame`], with the frame's moving list (`Cmd::Moving`)
    /// composed by the 3D core where it can be ([`eligible`], the 3D state
    /// and the rows' RAM lent, the pool's room): its rows drawn into the
    /// ring as they change, each tile of the area given its layers, the
    /// area cut out of the frame's damage (the 2D frame draws the rest of
    /// the window and the screen), and the scene rendered after it. Any
    /// other frame, or one that can't be composed, goes by the 2D path as
    /// [`Self::frame`]'s.
    pub fn frame_moving<C: r3d::Clock>(
        &mut self,
        frame: &mut Frame,
        clock: &mut C,
    ) -> Result<crate::Step, crate::Error> {
        // The planes first (a fade or an opening this frame ends), before
        // any of the list's work is done for a frame then refused.
        if self.job == crate::Job::None && !self.make_way(frame, clock) {
            return Err(crate::Error::Busy);
        }
        // R524: the list slid on the layer, when the switch says so and it
        // can be; a slide that can't go on handed back.
        if let Some(r) = self.slide_frame(frame, clock) {
            return r;
        }
        // With the switch on the slide stands in for the compose: its
        // scene closed and its ring and backdrops given back, so the
        // slide's picture has the room (slide-4 on the X51v, 2026-12-17:
        // the compose's ring, built ahead, held the pool, every slide
        // refused for its client).
        if self.slide.on {
            if self.job == crate::Job::None {
                self.quit(frame, Why::NoList);
            }
        // The look's fade's frame is a whole 2D frame flipped under the old
        // picture: no scene opened for it.
        } else if self.job == crate::Job::None && !self.aside_held() && !self.fade_wants_flip_soon()
        {
            let ticks = self.row_ticks();
            let t0 = ticks();
            let composed = match self.take_ahead(frame) {
                Some(area) => Ok(Some(area)),
                None => self.compose(frame),
            };
            if let Some(t) = self.three_d.as_deref_mut() {
                let us = ticks().wrapping_sub(t0);
                t.compose.stats.spend(&[0, 0, 0, 0, 0, us, 0, 0, 0]);
            }
            match composed {
                Ok(Some(area)) => frame.cut_damage(area),
                Ok(None) => {}
                Err(why) => {
                    self.quit(frame, why);
                    if let Some(t) = self.three_d.as_deref_mut()
                        && !matches!(why, Why::NoList | Why::Still)
                    {
                        t.compose.stats.skipped += 1;
                        t.compose.stats.why = Some(why);
                        let n = &mut t.compose.stats.by[why as usize];
                        *n = n.saturating_add(1);
                    }
                }
            }
        }
        self.frame(frame, clock)
    }

    /// K9: the next frame's moving-list rows drawn into the ring while
    /// the last frame renders or is copied (Calendar's drag on the X51v,
    /// os-0037-paging-27's trace: ~19 ms of rows drawn after each frame was
    /// handed in, before its render could start; 16 ms of render and
    /// 12.6 ms of copy after it, the CPU idle through both: ~49 ms a frame).
    /// A row the render in flight samples, and every row while a render
    /// chases the scan on the shown screen, is drawn into the program's own
    /// RAM and kept there ([`STAGE_ROWS`]): the 2700G's memory, which the
    /// render is reading, isn't touched (os-0037-paging-41: rows stored in
    /// it meanwhile slowed one render from 19.5 ms to 41, and the frames
    /// after it went aside). They go into the ring once it has ended, a
    /// copy alone. Where a copy follows the render, each strip (16 rows) is
    /// drawn only if it ends before the service next wants polling, so the
    /// copy starts as before. A render on the shown screen has nothing
    /// waiting for its end but this frame, so the work goes on past it
    /// (today-0144: Music's song list, its renders 17 ms: 11 of 32 looks
    /// gave up for too little time left, and the frame was made after the
    /// render instead, 33 fps); the core is glanced at between the strips,
    /// so the plan still learns when it ended. The rows' keys mark them drawn: the frame's own
    /// compose draws only what is left. Only for the compose's scene open
    /// over the same area. Rows drawn.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn rows_ahead<C: r3d::Clock>(&mut self, frame: &Frame, clock: &mut C) -> u32 {
        let (done, chasing) = match self.job {
            crate::Job::Copy { .. } => (true, false),
            crate::Job::Aside { .. } => (false, false),
            crate::Job::ThreeD => (false, true),
            _ => return 0,
        };
        let Ok((win, offset, area)) = eligible(frame) else {
            return 0;
        };
        let Some(t) = self.three_d.as_deref() else {
            return 0;
        };
        let st = &t.compose;
        let (Some(c), Some(_), Some(wake)) = (st.client, st.ring, st.wake) else {
            return 0;
        };
        // the next frame is made already (its rows wait for the ring)
        if st.landing.is_some() || st.ahead.is_some() {
            return 0;
        }
        let (inflight, strip_us, mut staged) = (st.inflight, st.strip_us, st.staged);
        if !self
            .open()
            .is_some_and(|s| s.owner == c.0 && Rect::new(s.x, s.y, s.w, s.h) == area)
        {
            return 0;
        }
        let Ok(ring) = self.ring_texture(c) else {
            return 0;
        };
        let c0 = i32::from(area.y) - i32::from(win.y) + offset;
        // a row kept out of the ring for now: the render in flight samples
        // its place (none once it is done), or chases the scan
        let aside = move |row: i32| {
            chasing
                || !done
                    && inflight.is_some_and(|(f0, n)| {
                        (row - f0).rem_euclid(r3d::RING as i32) < i32::from(n)
                    })
        };
        if self.keys_of(frame, c0, area.h).is_err() {
            return 0;
        }
        let ticks = self.row_ticks();
        let pics = self.two_d.pics();
        let (e, mem) = self.two_d.parts();
        let regs = &mut e.regs;
        let Some(w) = self.rows.as_deref_mut() else {
            return 0;
        };
        let n = usize::from(area.h);
        let ax = usize::from(area.x);
        let mut spent = [0u32; SPENT];
        let ring_row = |i: usize| (c0 + i as i32).rem_euclid(r3d::RING as i32) as usize;
        let dim = dim_under(frame, area);
        let salt = salt_of(dim);
        let fresh = |w: &[u32], i: usize| (key_at(&w[NOW..], i) ^ salt) | 1;
        let wanted = |w: &[u32], i: usize, staged: Option<(i32, u16)>| {
            let k = fresh(w, i);
            key_at(&w[KEYS..], ring_row(i)) != k && staged_key(w, staged, c0 + i as i32) != Some(k)
        };
        let (mut drawn, mut i, mut last_us) = (0u32, 0usize, strip_us);
        while i < n {
            if !wanted(w, i, staged) {
                i += 1;
                continue;
            }
            // kept in RAM: after the rows kept already, while they fit
            let keep = aside(c0 + i as i32);
            let at = match staged {
                _ if !keep => 0,
                None => 0,
                Some((f, k)) if f + i32::from(k) == c0 + i as i32 => usize::from(k),
                Some(_) => STAGE_ROWS,
            };
            let room = if keep { STAGE_ROWS - at } else { STRIP_ROWS };
            if room == 0 {
                i += 1;
                continue;
            }
            // the strip ends before the service's next poll, or waits
            let now = clock.now_us();
            if !chasing
                && (wake.wrapping_sub(now) > (1 << 31) || wake.wrapping_sub(now) < last_us + 300)
            {
                break;
            }
            if chasing && let Some(t) = self.three_d.as_deref_mut() {
                glance(&mut t.scene, regs, clock);
            }
            let start = i;
            while i < n
                && i - start < room.min(STRIP_ROWS)
                && aside(c0 + i as i32) == keep
                && wanted(w, i, staged)
            {
                i += 1;
            }
            let rows = i - start;
            let y0 = u32::from(area.y) + start as u32;
            let t0 = ticks();
            if draw_strip(&mut w[..MAX_W * rows], pics, frame, y0, None).is_err() {
                break;
            }
            lay_dim(&mut w[..MAX_W * rows], dim);
            let t1 = ticks();
            spent[1] = spent[1].wrapping_add(t1.wrapping_sub(t0));
            if keep {
                for j in 0..rows {
                    let m = classes(&w[j * MAX_W + ax..j * MAX_W + ax + usize::from(area.w)]);
                    let k = fresh(w, start + j);
                    for (s, v) in m.into_iter().enumerate() {
                        put64(w, STAGE_CLASSES + 8 * (at + j) + 2 * s, v);
                    }
                    put64(w, STAGE_KEYS + 2 * (at + j), k);
                }
                w.copy_within(..MAX_W * rows, STAGE_PX + MAX_W * at);
                let first = staged.map_or(c0 + start as i32, |(f, _)| f);
                staged = Some((first, (at + rows) as u16));
                last_us = last_us.max(clock.now_us().wrapping_sub(now));
                drawn += rows as u32;
                continue;
            }
            for j in 0..rows {
                let m = classes(&w[j * MAX_W + ax..j * MAX_W + ax + usize::from(area.w)]);
                let t = ring_row(start + j);
                let k = fresh(w, start + j);
                for (s, v) in m.into_iter().enumerate() {
                    put64(w, CLASSES + 8 * t + 2 * s, v);
                }
                put64(w, KEYS + 2 * t, k);
            }
            let t2 = ticks();
            spent[2] = spent[2].wrapping_add(t2.wrapping_sub(t1));
            if !r3d::ring_store(
                mem,
                &ring,
                c0 + start as i32,
                &w[ax..],
                (u32::from(area.w), MAX_W, rows as u32),
            ) {
                break;
            }
            spent[3] = spent[3].wrapping_add(ticks().wrapping_sub(t2));
            last_us = last_us.max(clock.now_us().wrapping_sub(now));
            drawn += rows as u32;
        }
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.stats.rows += drawn;
            t.compose.stats.spend(&spent);
            t.compose.strip_us = last_us;
            t.compose.staged = staged;
        }
        // R824: every row drawn or kept, the rest of the frame too
        if chasing && i >= n {
            let why = self.compose_ahead(frame, (win, offset, area), c, clock);
            if let Some(t) = self.three_d.as_deref_mut() {
                t.compose.stats.ahead_whys[usize::from(why).min(10)] += 1;
                t.compose.stats.aheads[0] += u32::from(why == 0);
            }
        }
        drawn
    }

    /// R824: `frame`, whose rows are all in the ring or kept for it,
    /// composed while the last frame's render chases the scan: its objects
    /// placed, its lists and region array made for the screen shown, every
    /// word kept in RAM ([`LocalMem::hold`]) and stored as the render ends.
    /// Then only the start is left to do. Until this the core waited ~5 ms
    /// a frame for them (today-0139 on the X51v: 11.7 ms of render in an
    /// 18.7 ms frame, 60 fps allowing 16.6).
    ///
    /// Only a list that just moves: the scene, layout, backdrop and overlay
    /// as the last frame's; any other frame is composed when handed in.
    /// The render may end meanwhile: nothing else waits for it. 0, or why
    /// not (1 nothing of the list to draw, 2 something else on its way).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn compose_ahead<C: r3d::Clock>(
        &mut self,
        frame: &Frame,
        (win, offset, area): (Rect, i32, Rect),
        c: ClientId,
        clock: &mut C,
    ) -> u8 {
        let Some(stamp) = frame.stamp() else {
            return 1;
        };
        if !frame.dirty().iter().any(|d| !d.intersect(&area).is_empty()) {
            return 1;
        }
        if self.layer().is_some()
            || self.layer_due()
            || self.two_d.depth_busy()
            || self.opening
            || self.fade_wants_flip_soon()
        {
            return 2;
        }
        let Some(under) = self.floor_of(frame) else {
            return 3;
        };
        let (floor, lit_at) = under;
        let mut pieces = [Piece::default(); LITS];
        let n = match lit_at {
            Some(_) => match lit_pieces(frame, area, &mut pieces) {
                Ok(n) => n,
                Err(_) => return 4,
            },
            None => 0,
        };
        let c0 = i32::from(area.y) - i32::from(win.y) + offset;
        let at = (offset, win.y, win.h);
        let over = over_box(frame, area);
        let Some(t) = self.three_d.as_deref_mut() else {
            return 5;
        };
        let st = &mut t.compose;
        let has = |b: Option<(Handle, (usize, u32), Rect)>, f| {
            b.is_some_and(|(_, g, a)| {
                g == f && back_lacks(Some(a), area).0.iter().all(|(y0, y1)| y0 >= y1)
            })
        };
        let layout = Layout::of(n);
        if st.at == at
            || st.layout != layout
            || !has(st.back, floor)
            || n > 0 && !lit_at.is_some_and(|l| has(st.lit, (l, floor.1)))
            || over.is_some() && st.over.and_then(|(_, k)| k) != over
        {
            return 7;
        }
        if !self.cold_rows(frame, area, c0).is_ok_and(|n| n.0 == 0)
            || !self.kept_whole(frame, area, c0)
        {
            return 8;
        }
        let (_, mem) = self.two_d.parts();
        if !mem.hold() {
            return 9;
        }
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.at = at;
        }
        self.steady = true;
        let lit_at = lit_at.filter(|_| n > 0);
        let placed = self.place_all(frame, (area, c0), c, (floor, lit_at), &pieces[..n], layout);
        let safe = self.two_d.screens()[0];
        let (e, mem) = self.two_d.parts();
        let Some(t) = self.three_d.as_deref_mut() else {
            mem.unhold();
            return 5;
        };
        glance(&mut t.scene, &mut e.regs, clock);
        if placed.is_ok()
            && let Some(s) = t.scene.as_mut().filter(|s| s.live)
        {
            let target = Self::target(s, safe);
            // (not made: the lists are, as it is handed in)
            let _ = s.r.prepare(&mut e.regs, mem, clock, target);
            s.r.glance(&mut e.regs, clock);
        }
        mem.unhold();
        if placed.is_err() {
            return 10;
        }
        let st = &mut t.compose;
        st.ahead = Some(Ahead {
            stamp,
            damage: damage_of(frame),
            floor: under,
            area,
        });
        0
    }

    /// Whether every row kept in RAM is `frame`'s, in its window (whose
    /// keys are in the rows' RAM).
    fn kept_whole(&self, frame: &Frame, area: Rect, c0: i32) -> bool {
        let Some((first, n)) = self.three_d.as_deref().and_then(|t| t.compose.staged) else {
            return true;
        };
        let Some(w) = self.rows.as_deref() else {
            return false;
        };
        let salt = salt_of(dim_under(frame, area));
        let from = first - c0;
        from >= 0
            && from + i32::from(n) <= i32::from(area.h)
            && (0..usize::from(n)).all(|j| {
                key_at(&w[STAGE_KEYS..], j) == (key_at(&w[NOW..], from as usize + j) ^ salt) | 1
            })
    }

    /// The area of the frame composed while the last one rendered, if it is
    /// `frame` and all it was made of still holds (R824).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn take_ahead(&mut self, frame: &Frame) -> Option<Rect> {
        let t = self.three_d.as_deref_mut()?;
        let a = t.compose.ahead.take()?;
        let mine = t.compose.client?.0;
        let s = t.scene.as_mut().filter(|s| s.live && s.owner == mine)?;
        let held = !s.r.take_lost() && Rect::new(s.x, s.y, s.w, s.h) == a.area;
        let same = held
            && frame.stamp() == Some(a.stamp)
            && damage_of(frame) == a.damage
            && self.floor_of(frame) == Some(a.floor)
            && self.layer().is_none()
            && !self.layer_due()
            && !self.two_d.depth_busy()
            && !self.opening;
        if same && let Some(t) = self.three_d.as_deref_mut() {
            t.compose.stats.aheads[1] += 1;
        }
        same.then_some(a.area)
    }

    /// The render in flight has ended: the rows of the frame composed ahead
    /// go into the ring.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(crate) fn land_rows(&mut self) {
        let Some(t) = self.three_d.as_deref_mut() else {
            return;
        };
        let Some((first, n, x, width)) = t.compose.landing.take() else {
            return;
        };
        let Some(ring) = t.compose.client.and_then(|c| self.ring_texture(c).ok()) else {
            return;
        };
        let ticks = self.row_ticks();
        let t0 = ticks();
        let (_, mem) = self.two_d.parts();
        if let Some(w) = self.rows.as_deref_mut() {
            let _ = r3d::ring_store(
                mem,
                &ring,
                first,
                &w[STAGE_PX + usize::from(x)..],
                (u32::from(width), MAX_W, u32::from(n)),
            );
        }
        if let Some(t) = self.three_d.as_deref_mut() {
            let us = ticks().wrapping_sub(t0);
            t.compose.stats.spend(&[0, 0, 0, us]);
        }
    }

    /// How many of the list's rows this frame the ring doesn't hold, and
    /// nor do the rows waiting for it; this frame's keys left in the rows'
    /// RAM for [`Self::draw_rows`].
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn cold_rows(&mut self, frame: &Frame, area: Rect, c0: i32) -> Result<(u32, i32), Why> {
        self.keys_of(frame, c0, area.h)?;
        let ticks = self.row_ticks();
        let (held, staged) = self.three_d.as_deref().map_or((false, None), |t| {
            (t.compose.ring.is_some(), t.compose.staged)
        });
        let w = self.rows.as_deref_mut().ok_or(Why::No3d)?;
        let t0 = ticks();
        let n = usize::from(area.h);
        let salt = salt_of(dim_under(frame, area));
        let mut first = None;
        let cold = (0..n).filter(|&i| {
            let k = (key_at(&w[NOW..], i) ^ salt) | 1;
            let row = c0 + i as i32;
            let at = row.rem_euclid(r3d::RING as i32) as usize;
            let c = !held || key_at(&w[KEYS..], at) != k && staged_key(w, staged, row) != Some(k);
            if c && first.is_none() {
                first = Some(row);
            }
            c
        });
        let cold = cold.count() as u32;
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose
                .stats
                .spend(&[ticks().wrapping_sub(t0), 0, 0, 0, 0, 0, 0]);
        }
        Ok((cold, first.unwrap_or(0)))
    }

    /// `frame`'s keys for `n` content rows from `c0` in the rows' RAM
    /// ([`NOW`]), worked out only if it doesn't hold them: a drag's frame is
    /// built while the last one renders and its keys made then, each pass,
    /// and made again as it was handed in, ~2.3 ms of the ~9 before its
    /// render could start (Calendar, today-0100). Rule 0: a retained tree
    /// (hwui, DWM) compares its nodes' dirty bits; ours needs none from the
    /// apps, a frame's own stamp says it hasn't changed.
    #[inline(never)]
    pub(crate) fn keys_of(&mut self, frame: &Frame, c0: i32, n: u16) -> Result<(), Why> {
        let t = self.three_d.as_deref_mut().ok_or(Why::No3d)?;
        let want = frame.stamp().map(|s| (s, c0, n));
        if want.is_some() && t.compose.keyed == want {
            return Ok(());
        }
        let ticks = t.compose.ticks;
        let w = self.rows.as_deref_mut().ok_or(Why::No3d)?;
        let t0 = ticks();
        let _ = content_keys(frame, c0, &mut w[NOW..NOW + 2 * usize::from(n)]);
        t.compose.keyed = want;
        let us = ticks().wrapping_sub(t0);
        t.compose.stats.spend(&[us, 0, 0, 0, 0, 0, 0]);
        Ok(())
    }

    /// R813: the list in `frame` (the one last handed in) made ready for a
    /// finger while nothing moves: each call draws a few of its rows the
    /// ring doesn't hold (about 4 ms on the X51v), then copies its backdrop;
    /// `false` once there is nothing left to do for this frame. A page
    /// opening, a tab or a jump by letter drew its whole window in the one
    /// frame that first composed it, 280-378 ms on the X51v with the loop
    /// held (today-0098); now that frame and any before the rows are in go
    /// by 2D ([`Why::Cold`]), and the first frame of a drag finds them
    /// drawn. Rule 0: a toolkit of the textbook paints a list's layer the
    /// first time it scrolls (Android's hwui, Windows' DWM surfaces), the
    /// hitch at the touch; ours paints it between touches.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn rows_warm(&mut self, frame: &Frame) -> bool {
        let Some(t) = self.three_d.as_deref_mut() else {
            return false;
        };
        t.compose.warms = true;
        let mine = t.compose.client;
        // (the slide, when switched on, needs no rows ahead: R524)
        if self.slide.on {
            return self.warm_ended(7);
        }
        // (why it ended, for the run's log: today-0100's first drag in
        // Music found 710 rows missing)
        // (an open scene of ours has its rows; another's keeps the core)
        if self.rows.is_none() {
            return self.warm_ended(1);
        }
        if self.open().is_some() {
            return self.warm_ended(2);
        }
        let Ok((win, offset, area)) = eligible(frame) else {
            return self.warm_ended(3);
        };
        if self.layer().is_some() || self.layer_due() {
            return self.warm_ended(4);
        }
        // an opening: once it has landed
        if self.two_d.depth_busy() || self.opening {
            return true;
        }
        let Some((floor, lit_at)) = self.floor_of(frame) else {
            return self.warm_ended(5);
        };
        let c = match mine {
            Some(c) => c,
            None => {
                let Some(c) = self.client(QUOTA) else {
                    return self.warm_refused(Why::RoomClient);
                };
                if let Some(t) = self.three_d.as_deref_mut() {
                    t.compose.client = Some(c);
                }
                c
            }
        };
        let ring = match self.ring_texture(c) {
            Ok(t) => t,
            Err(why) => return self.warm_refused(why),
        };
        let c0 = i32::from(area.y) - i32::from(win.y) + offset;
        // (none waits for a ring no render samples)
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.staged = None;
        }
        if self.cold_rows(frame, area, c0).is_ok_and(|n| n.0 > 0) {
            return self.warm_strip(frame, &ring, area, c0) || self.warm_ended(6);
        }
        // the rows in: the backdrop's copies, one a call
        let held = |b: Option<(Handle, (usize, u32), Rect)>, f| {
            b.is_some_and(|(_, g, a)| {
                g == f && back_lacks(Some(a), area).0.iter().all(|(y0, y1)| y0 >= y1)
            })
        };
        let (back, lit) = self
            .three_d
            .as_deref()
            .map_or((None, None), |t| (t.compose.back, t.compose.lit));
        // (a slice of it: whole, each held the loop ~40 ms on the X51v just
        // as a list's window had landed, today-0132)
        if !held(back, floor) {
            let part = back_slice(back.filter(|b| b.1 == floor).map(|b| b.2), area);
            return match self.back_texture(c, false, floor, part) {
                Ok(_) => true,
                Err(why) => self.warm_refused(why),
            };
        }
        if let Some(at) = lit_at
            && !held(lit, (at, floor.1))
        {
            let floor = (at, floor.1);
            let part = back_slice(lit.filter(|b| b.1 == floor).map(|b| b.2), area);
            return match self.back_texture(c, true, floor, part) {
                Ok(_) => true,
                Err(why) => self.warm_refused(why),
            };
        }
        self.warm_ended(0)
    }

    /// [`Self::rows_warm`] ended, and where ([`Stats::warm_end`]). `false`.
    fn warm_ended(&mut self, at: u8) -> bool {
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.stats.warm_end = at;
        }
        false
    }

    /// [`Self::rows_warm`] refused, counted as a frame's refusal is: the
    /// program gives back room (R559) and asks again. `false`.
    fn warm_refused(&mut self, why: Why) -> bool {
        if let Some(t) = self.three_d.as_deref_mut() {
            let st = &mut t.compose.stats;
            st.warm_end = 7;
            st.skipped += 1;
            st.why = Some(why);
            st.by[why as usize] = st.by[why as usize].saturating_add(1);
        }
        false
    }

    /// [`Self::rows_warm`]'s next rows: the first ones the ring lacks.
    /// `false` if they couldn't be drawn.
    #[inline(never)]
    fn warm_strip(&mut self, frame: &Frame, ring: &Texture, area: Rect, c0: i32) -> bool {
        /// Rows a call: half a strip, so a touch waits under one 5 ms
        /// reading for the loop.
        const ROWS: usize = STRIP_ROWS / 2;
        let ticks = self.row_ticks();
        let pics = self.two_d.pics();
        let (_, mem) = self.two_d.parts();
        let Some(w) = self.rows.as_deref_mut() else {
            return false;
        };
        let (n, ax) = (usize::from(area.h), usize::from(area.x));
        let dim = dim_under(frame, area);
        let salt = salt_of(dim);
        let fresh = |w: &[u32], i: usize| (key_at(&w[NOW..], i) ^ salt) | 1;
        let ring_row = |i: usize| (c0 + i as i32).rem_euclid(r3d::RING as i32) as usize;
        let lacks = |w: &[u32], i: usize| key_at(&w[KEYS..], ring_row(i)) != fresh(w, i);
        let Some(start) = (0..n).find(|&i| lacks(w, i)) else {
            return false;
        };
        let rows = (start..n.min(start + ROWS))
            .take_while(|&i| lacks(w, i))
            .count();
        let t0 = ticks();
        let y0 = u32::from(area.y) + start as u32;
        if draw_strip(&mut w[..MAX_W * rows], pics, frame, y0, None).is_err() {
            return false;
        }
        lay_dim(&mut w[..MAX_W * rows], dim);
        let t1 = ticks();
        for j in 0..rows {
            let m = classes(&w[j * MAX_W + ax..j * MAX_W + ax + usize::from(area.w)]);
            let (t, k) = (ring_row(start + j), fresh(w, start + j));
            for (s, v) in m.into_iter().enumerate() {
                put64(w, CLASSES + 8 * t + 2 * s, v);
            }
            put64(w, KEYS + 2 * t, k);
        }
        let t2 = ticks();
        let ok = r3d::ring_store(
            mem,
            ring,
            c0 + start as i32,
            &w[ax..],
            (u32::from(area.w), MAX_W, rows as u32),
        );
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.stats.rows += rows as u32;
            t.compose.stats.spend(&[
                0,
                t1.wrapping_sub(t0),
                t2.wrapping_sub(t1),
                ticks().wrapping_sub(t2),
                0,
                0,
                0,
            ]);
        }
        ok
    }

    /// The compose's copies in the 2700G's memory lost (Game Mode's
    /// hand-back): the ring's rows hold nothing, the overlay nothing drawn,
    /// no last frame; the backdrop is copied again (its key no floor's).
    /// Its blocks stay allocated.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub(crate) fn compose_lost(&mut self) {
        if let Some(t) = self.three_d.as_deref_mut() {
            let st = &mut t.compose;
            (st.last, st.placed) = (None, None);
            st.back = st.back.map(|(h, _, a)| (h, (usize::MAX, 0), a));
            st.lit = st.lit.map(|(h, _, a)| (h, (usize::MAX, 0), a));
            st.over = st.over.map(|(h, _)| (h, None));
            (st.staged, st.landing, st.ahead) = (None, None, None);
        }
        if let Some(words) = self.rows.as_deref_mut() {
            words[KEYS..NOW].fill(0);
        }
    }

    /// The compose's scene closed if it holds the 3D core: it is only a
    /// speed-up, so a client's own scene (the carousel's) or a one-off
    /// render (a face halved) comes first. Its area goes back to 2D, the
    /// next frame drawn whole. `true` if it was open.
    pub(crate) fn compose_yield(&mut self) -> bool {
        let Some(t) = self.three_d.as_deref_mut() else {
            return false;
        };
        let Some(c) = t.compose.client else {
            return false;
        };
        let Some(s) = t.scene.as_mut().filter(|s| s.live && s.owner == c.0) else {
            return false;
        };
        let freed = s.r.release_in_place(&mut self.pool);
        debug_assert!(freed, "the scene's regions not in the pool");
        s.live = false;
        (t.compose.last, t.compose.ahead) = (None, None);
        self.two_d.invalidate_all();
        true
    }

    /// Ends the compose for this frame: the scene closed (its area back to
    /// 2D, the frame told to draw it if a held render owed it pixels), and
    /// with no list at all the ring and backdrop given back.
    #[inline(never)]
    pub(crate) fn quit(&mut self, frame: &mut Frame, why: Why) {
        let Some(t) = self.three_d.as_deref_mut() else {
            return;
        };
        let st = &mut t.compose;
        (st.last, st.ahead) = (None, None);
        let Some(c) = st.client else {
            return;
        };
        if let Some(s) = t.scene.as_mut().filter(|s| s.live && s.owner == c.0) {
            // Both screens hold the area as last rendered (amendment P's
            // copies); only tiles a held render still owes are stale.
            if s.r.dirty() != 0 {
                frame.damage(Rect::new(s.x, s.y, s.w, s.h));
            }
            let freed = s.r.release_in_place(&mut self.pool);
            debug_assert!(freed, "the scene's regions not in the pool");
            // Closed where it lies, its room kept (taken out, it was a 12
            // KiB frame).
            s.live = false;
        }
        if why == Why::NoList {
            let st = &mut t.compose;
            let blocks = [
                st.ring.take(),
                st.back.take().map(|b| b.0),
                st.lit.take().map(|b| b.0),
                st.over.take().map(|o| o.0),
            ];
            for h in blocks.into_iter().flatten() {
                let _ = self.free(c, h);
            }
        }
    }

    /// The frame's list made ready for the 3D core (see
    /// [`Self::frame_moving`]): the area to cut from the 2D frame's
    /// damage, `None` with nothing to render (the scene kept), or why
    /// not.
    #[inline(never)]
    fn compose(&mut self, frame: &mut Frame) -> Result<Option<Rect>, Why> {
        // (a frame not looked at below, an app opening, forgets it)
        let met = self
            .three_d
            .as_deref_mut()
            .is_some_and(|t| core::mem::take(&mut t.compose.covered));
        let (win, offset, area) = eligible(frame)?;
        if self.three_d.is_none() || self.rows.is_none() {
            return Err(Why::No3d);
        }
        if self.layer().is_some() || self.layer_due() {
            return Err(Why::Layer);
        }
        if self.two_d.depth_busy() || self.opening {
            return Err(Why::Depth);
        }
        let (floor, lit_at) = self.floor_of(frame).ok_or(Why::Floor)?;
        let mine = self.three_d.as_deref().and_then(|t| t.compose.client);
        let ours_same = match self.open() {
            Some(s) if Some(s.owner) != mine.map(|c| c.0) => return Err(Why::Scene),
            Some(s) => Rect::new(s.x, s.y, s.w, s.h) == area,
            None => false,
        };
        if !frame.dirty().iter().any(|d| !d.intersect(&area).is_empty()) {
            return if ours_same { Ok(None) } else { Err(Why::Still) };
        }
        let c = match mine {
            Some(c) => c,
            None => {
                let c = self.client(QUOTA).ok_or(Why::RoomClient)?;
                if let Some(t) = self.three_d.as_deref_mut() {
                    t.compose.client = Some(c);
                }
                c
            }
        };
        let c0 = i32::from(area.y) - i32::from(win.y) + offset;
        let (cold, first) = self.cold_rows(frame, area, c0)?;
        if let Some(t) = self.three_d.as_deref_mut() {
            // Standing still, a picture in the list moves (the Music card's
            // record): the 2D engine draws what changed where the CPU
            // would draw its every row, every frame (R813).
            let at = (offset, win.y, win.h);
            let still = core::mem::replace(&mut t.compose.at, at) == at;
            let most = if still {
                STILL_ROWS
            } else {
                u32::from(area.h) / 2
            };
            // Something large laid over a list that stands still (Start, a
            // menu, a sheet): the 2D engine draws it as it draws any, where
            // the overlay is the CPU's, every pixel of its box (R821, the
            // X51v's today-0136: 143-204 ms as Start opened over an app, and
            // again as it closed).
            // So too the first frame that finds one over a list not known to
            // stand still: an app's first after its opening was Start opening
            // over it, 136-160 ms with the overlay drawn by the CPU (the
            // X51v's today-0139 to 0142). A list that moves on under it is
            // composed from its next frame.
            let large = over_key(frame, area).is_some_and(|(_, b)| {
                u32::from(b.w) * u32::from(b.h) * OVER_SHARE > u32::from(area.w) * u32::from(area.h)
            });
            t.compose.covered = large;
            if large && (still || !met) {
                return Err(Why::Covered);
            }
            if t.compose.warms && cold > most {
                if !still {
                    t.compose.stats.cold = [cold as i32, i32::from(area.h), c0, first];
                }
                return Err(Why::Cold);
            }
        }
        // The list's Aero glass: the lit backdrop under it (R536), where
        // glass in the window reads one; its pieces pick the layout (R592).
        let mut pieces = [Piece::default(); LITS];
        let n = match lit_at {
            Some(_) => lit_pieces(frame, area, &mut pieces)?,
            None => 0,
        };
        let layout = Layout::of(n);
        if !ours_same {
            if self.open().is_some() {
                self.quit(frame, Why::Still);
            }
            let params = if self.lists_on_die {
                rp_vram_map::LISTS_ON_DIE
            } else {
                rp_vram_map::PARAMS
            };
            // The scene's room was made at `lend_rows`: made again in
            // place here, no renderer on this deep stack.
            self.reopen(c, area, params).map_err(|_| Why::RoomScene)?;
            if let Some(s) = self.open_mut() {
                s.r.set_select(Some(layout.allow()));
            }
            if let Some(t) = self.three_d.as_deref_mut() {
                t.compose.layout = layout;
                t.compose.placed = None;
            }
        } else if self.three_d.as_deref().map(|t| t.compose.layout) != Some(layout) {
            // Another layout in the same scene: every object moves slot,
            // so every tile is drawn again.
            if let Some(s) = self.open_mut() {
                s.r.set_select(Some(layout.allow()));
                s.r.invalidate(0, 0, i32::from(area.w), i32::from(area.h));
            }
            if let Some(t) = self.three_d.as_deref_mut() {
                t.compose.layout = layout;
            }
        }
        // K9: a moving list's frames are alike (the same layers, the rows
        // moved): the steady rule plans them (5/4 of the last render, never
        // under the slowest recent x 11/10) where the spike rule's twice
        // the last sent every one aside and copied (os-0037-paging-37:
        // 13-16 ms renders, a 24.5 ms band, every frame aside, ~34 ms a
        // frame, 29.5 fps); one that outruns its plan sends the next ones
        // back to the spike rule for a while (`spike_guard`).
        self.steady = true;
        let lit_at = lit_at.filter(|_| n > 0);
        self.place_all(frame, (area, c0), c, (floor, lit_at), &pieces[..n], layout)?;
        Ok(Some(area))
    }

    /// The scene of a composed frame: its textures, its rows, its overlay
    /// and every object where this frame has it.
    #[inline(never)]
    fn place_all(
        &mut self,
        frame: &Frame,
        (area, c0): (Rect, i32),
        c: ClientId,
        (floor, lit_at): ((usize, u32), Option<usize>),
        pieces: &[Piece],
        layout: Layout,
    ) -> Result<(), Why> {
        let ring = self.ring_texture(c)?;
        let back = self.back_texture(c, false, floor, area)?;
        let lit = match lit_at {
            Some(at) => Some(self.back_texture(c, true, (at, floor.1), area)?),
            None => None,
        };
        let kinds = self.draw_rows(frame, ring, area, c0, layout)?;
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.inflight = Some((c0, area.h));
        }
        let over = self.overlay(frame, c, area)?;
        let ticks = self.row_ticks();
        let t0 = ticks();
        self.place(frame, area, c0, (ring, back), &kinds, over, layout)?;
        self.place_lit(area, lit, pieces, layout)?;
        if let Some(t) = self.three_d.as_deref_mut() {
            let us = ticks().wrapping_sub(t0);
            t.compose.stats.spend(&[0, 0, 0, 0, 0, 0, us, 0, 0]);
        }
        Ok(())
    }

    /// A block shaped as the ring (512 x 512 ARGB8888, its alpha blended):
    /// the ring's, or the overlay's (R420).
    #[inline(never)]
    fn ring_block(&mut self, c: ClientId) -> Result<Handle, Why> {
        self.upload_with(c, r3d::RING_CODE, r3d::format::ARGB8888, 1, |pool, _| {
            r3d::ring(pool)
        })
        .map_err(|_| Why::RoomRing)
    }

    /// The ring's texture, made (and every row forgotten) if none.
    fn ring_texture(&mut self, c: ClientId) -> Result<Texture, Why> {
        let held = self.three_d.as_deref().and_then(|t| t.compose.ring);
        let h = match held {
            Some(h) => h,
            None => {
                let h = self.ring_block(c)?;
                if let Some(w) = self.rows.as_deref_mut() {
                    w[KEYS..NOW].fill(0);
                }
                if let Some(t) = self.three_d.as_deref_mut() {
                    t.compose.ring = Some(h);
                }
                h
            }
        };
        self.texture(c, h).map_err(|_| Why::RoomRingTexture)
    }

    /// The lit backdrop's pieces set in their slots (the rest emptied),
    /// marking nothing: the frame's damage marks the tiles (a list that
    /// moved is damaged whole).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn place_lit(
        &mut self,
        area: Rect,
        lit: Option<Texture>,
        pieces: &[Piece],
        layout: Layout,
    ) -> Result<(), Why> {
        let (_, mem) = self.two_d.parts();
        let Some(t) = self.three_d.as_deref_mut() else {
            return Err(Why::No3d);
        };
        let s = t.scene.as_mut().filter(|s| s.live).ok_or(Why::Scene)?;
        for k in 0..layout.lits {
            let d = lit.and_then(|tex| pieces.get(k).map(|p| p.draw(area, tex)));
            s.r.set_quiet(mem, LIT + k, d.as_ref())
                .map_err(|_| Why::RoomLit)?;
        }
        Ok(())
    }

    /// What the list is composed over, as the 2D paths read it: the floor
    /// picture (place, generation) and its lit copy, or, for a frame with
    /// no floor, the wallpaper and its frost.
    pub(crate) fn floor_of(&self, frame: &Frame) -> Option<((usize, u32), Option<usize>)> {
        if frame.floor_picture() {
            Some((self.two_d.floor_picture()?, self.two_d.floor_lit()))
        } else {
            self.two_d.wallpaper_floor()
        }
    }

    /// The backdrop's texture (`lit`: its lit copy's, R536): the rows of
    /// `area` it lacks copied from the floor picture, all of them when the
    /// floor or the columns changed ([`store_back`]).
    fn back_texture(
        &mut self,
        c: ClientId,
        lit: bool,
        floor: (usize, u32),
        area: Rect,
    ) -> Result<Texture, Why> {
        let held = self
            .three_d
            .as_deref()
            .and_then(|t| if lit { t.compose.lit } else { t.compose.back });
        let h = match held {
            Some((h, ..)) => h,
            None => self
                .upload_with(c, BACK_CODE, r3d::format::RGB565, 1, |pool, _| {
                    Some(
                        r3d::blank(pool, BACK_CODE, r3d::format::RGB565)?
                            .with_modes(r3d::address::CLAMP, r3d::address::WRAP),
                    )
                })
                .map_err(|_| Why::RoomBack)?,
        };
        let tex = self.texture(c, h).map_err(|_| Why::RoomBack)?;
        let has = held.and_then(|(_, f, a)| (f == floor).then_some(a));
        let (lacks, now) = back_lacks(has, area);
        let rows: u32 = lacks
            .iter()
            .map(|(y0, y1)| u32::from(y1.saturating_sub(*y0)))
            .sum();
        let ticks = self.row_ticks();
        let t0 = ticks();
        let (_, mem) = self.two_d.parts();
        for r in lacks {
            store_back(mem, &tex, floor.0, area, r);
        }
        if let Some(t) = self.three_d.as_deref_mut() {
            let st = &mut t.compose;
            *(if lit { &mut st.lit } else { &mut st.back }) = Some((h, floor, now));
            st.stats.backs = st.stats.backs.wrapping_add(rows);
            st.stats
                .spend(&[0, 0, 0, 0, ticks().wrapping_sub(t0), 0, 0]);
        }
        Ok(tex)
    }

    /// The list's overlay in `area` (R420, [`Frame::over_cmds`]): drawn by
    /// the CPU into the overlay texture (texel = the area's pixel) when its
    /// key changed, over its box rounded out to whole tiles. Returns its
    /// texture and box (area co-ordinates), if any, and the tiles to render
    /// again for it (the old box and the new, when it changed).
    #[inline(never)]
    fn overlay(&mut self, frame: &Frame, c: ClientId, area: Rect) -> Result<Over, Why> {
        let now = over_box(frame, area);
        let held = self.three_d.as_deref().and_then(|t| t.compose.over);
        let Some((key, b)) = now else {
            // None now: the old box's tiles render again without it.
            if let Some(t) = self.three_d.as_deref_mut() {
                t.compose.over = held.map(|(h, _)| (h, None));
            }
            return Ok(Over {
                tex: None,
                redo: held.and_then(|(_, k)| k).map(|(_, b)| b),
            });
        };
        let (h, drawn) = match held {
            Some(o) => o,
            None => (self.ring_block(c)?, None),
        };
        let tex = self.texture(c, h).map_err(|_| Why::RoomRingTexture)?;
        let mut redo = None;
        if drawn != Some((key, b)) {
            let pics = self.two_d.pics();
            let floor_at = self.two_d.floor_picture().map(|(at, _)| at);
            let (_, mem) = self.two_d.parts();
            let w = self.rows.as_deref_mut().ok_or(Why::No3d)?;
            let screen = Rect::new(area.x + b.x, area.y + b.y, b.w, b.h);
            let (sx, n) = (usize::from(screen.x), usize::from(b.w));
            let mut y = 0;
            while y < b.h {
                let rows = (b.h - y).min(STRIP_ROWS as u16);
                let strip = &mut w[..MAX_W * usize::from(rows)];
                {
                    // The backdrop picture read where it lives, a pixel a
                    // time, for a fill or panel over the floor (a toast's
                    // rows, once per toast: R757).
                    // (two to a word, read once: ~0.85 us each on the X51v)
                    let m: &M = mem;
                    let last = core::cell::Cell::new((usize::MAX, 0));
                    let read = |i: usize| {
                        let at = floor_at? + 2 * i;
                        let w = match last.get() {
                            (a, w) if a == at & !3 => w,
                            _ => m.load(at & !3)?,
                        };
                        last.set((at & !3, w));
                        Some(if at & 2 == 0 {
                            w as u16
                        } else {
                            (w >> 16) as u16
                        })
                    };
                    let floor: Option<&dyn Fn(usize) -> Option<u16>> =
                        floor_at.map(|_| &read as &dyn Fn(usize) -> Option<u16>);
                    draw_strip(
                        strip,
                        pics,
                        frame,
                        u32::from(screen.y + y),
                        Some((screen, floor)),
                    )?;
                }
                let ok = r3d::store_rows(
                    mem,
                    &tex,
                    (u32::from(b.x), i32::from(b.y + y)),
                    &strip[sx..],
                    (n as u32, MAX_W, u32::from(rows)),
                );
                if !ok {
                    return Err(Why::RoomRows);
                }
                y += rows;
            }
            redo = Some(drawn.map_or(b, |(_, old)| old.union(&b)));
        }
        if let Some(t) = self.three_d.as_deref_mut() {
            t.compose.over = Some((h, Some((key, b))));
        }
        Ok(Over {
            tex: Some((tex, b)),
            redo,
        })
    }

    /// Draws into the ring the area's rows (content rows `c0..`) whose
    /// keys changed, sorting each drawn row's 8-pixel columns into the
    /// class bits; then gives each tile its kind. Returns each tile row's
    /// kinds: its columns all opaque, all clear, each row one colour.
    fn draw_rows(
        &mut self,
        frame: &Frame,
        ring: Texture,
        area: Rect,
        c0: i32,
        layout: Layout,
    ) -> Result<Kinds, Why> {
        let ticks = self.row_ticks();
        let pics = self.two_d.pics();
        let (_, mem) = self.two_d.parts();
        let w = self.rows.as_deref_mut().ok_or(Why::No3d)?;
        let n = usize::from(area.h);
        let (ax, cols) = (usize::from(area.x), usize::from(area.w) / 8);
        // (this frame's keys are in `w` already: [`Self::cold_rows`])
        let mut spent = [0u32; SPENT];
        let ring_row = |i: usize| (c0 + i as i32).rem_euclid(RING as i32) as usize;
        // Content keys are never 0 (0: nothing held): the low bit set; a
        // dim in each (a new dim draws the rows again).
        let dim = dim_under(frame, area);
        let salt = salt_of(dim);
        let fresh = |w: &[u32], i: usize| (key_at(&w[NOW..], i) ^ salt) | 1;
        // The rows drawn while the last render ran, still as this frame has
        // them: into the ring, a copy alone (the rest is dropped).
        let staged = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.compose.staged.take());
        let kept = |w: &[u32], i: usize| staged_key(w, staged, c0 + i as i32) == Some(fresh(w, i));
        // (R824: composed beside a render, all of them are this frame's and
        // wait for its end, [`Graphics::land_rows`])
        let wait = mem.holding();
        let landing = staged
            .filter(|_| wait)
            .map(|(first, n)| (first, n, area.x, area.w));
        if let Some((first, _)) = staged {
            let mut i = 0;
            while i < n {
                if !kept(w, i) {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < n && kept(w, i) {
                    i += 1;
                }
                let at = (c0 + start as i32 - first) as usize;
                let px = STAGE_PX + MAX_W * at + ax;
                if !wait
                    && !r3d::ring_store(
                        mem,
                        &ring,
                        c0 + start as i32,
                        &w[px..],
                        (u32::from(area.w), MAX_W, (i - start) as u32),
                    )
                {
                    return Err(Why::RoomRingRows);
                }
                for j in 0..i - start {
                    let t = ring_row(start + j);
                    w.copy_within(
                        STAGE_CLASSES + 8 * (at + j)..STAGE_CLASSES + 8 * (at + j + 1),
                        CLASSES + 8 * t,
                    );
                    w.copy_within(
                        STAGE_KEYS + 2 * (at + j)..STAGE_KEYS + 2 * (at + j + 1),
                        KEYS + 2 * t,
                    );
                }
            }
        }
        let mut drawn = 0;
        let mut i = 0;
        while i < n {
            if key_at(&w[KEYS..], ring_row(i)) == fresh(w, i) {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && i - start < STRIP_ROWS && key_at(&w[KEYS..], ring_row(i)) != fresh(w, i)
            {
                i += 1;
            }
            let rows = i - start;
            let y0 = u32::from(area.y) + start as u32;
            let t0 = ticks();
            draw_strip(&mut w[..MAX_W * rows], pics, frame, y0, None)?;
            lay_dim(&mut w[..MAX_W * rows], dim);
            let t1 = ticks();
            spent[1] = spent[1].wrapping_add(t1.wrapping_sub(t0));
            for j in 0..rows {
                let m = classes(&w[j * MAX_W + ax..j * MAX_W + ax + 8 * cols]);
                let t = ring_row(start + j);
                let k = fresh(w, start + j);
                for (s, v) in m.into_iter().enumerate() {
                    put64(w, CLASSES + 8 * t + 2 * s, v);
                }
                put64(w, KEYS + 2 * t, k);
            }
            let t2 = ticks();
            spent[2] = spent[2].wrapping_add(t2.wrapping_sub(t1));
            let ok = r3d::ring_store(
                mem,
                &ring,
                c0 + start as i32,
                &w[ax..],
                (u32::from(area.w), MAX_W, rows as u32),
            );
            if !ok {
                return Err(Why::RoomRingRows);
            }
            spent[3] = spent[3].wrapping_add(ticks().wrapping_sub(t2));
            drawn += rows as u32;
        }
        // Each tile's kind from its 16 rows' class bits.
        let class = |w: &[u32], t: usize, s: usize| key_at(&w[CLASSES + 8 * t..], s);
        // Opaque, clear, and the layout's band (R592).
        let masks = [0, 1, layout.band_mask()];
        let mut kinds = [[0u64; 3]; TILE_ROWS];
        for (ty, k) in kinds.iter_mut().enumerate().take(n / 16) {
            *k = [!0; 3];
            for i in ty * 16..ty * 16 + 16 {
                for (m, &s) in k.iter_mut().zip(&masks) {
                    *m &= class(w, ring_row(i), s);
                }
            }
        }
        let Some(t) = self.three_d.as_deref_mut() else {
            return Err(Why::No3d);
        };
        if landing.is_some() {
            t.compose.landing = landing;
        }
        t.compose.stats.rows += drawn;
        t.compose.stats.spend(&spent);
        t.compose.kinds = kinds;
        let s = t.scene.as_mut().filter(|s| s.live).ok_or(Why::Scene)?;
        for (ty, k) in kinds.iter().enumerate().take(n / 16) {
            s.r.set_kind_row(ty as u32, kind_planes(k));
        }
        Ok(kinds)
    }

    /// Sets the scene's objects at this frame's offset (marking nothing)
    /// and marks the tiles the frame's damage meets in the area, but those
    /// showing only the backdrop now and last frame.
    // Per-frame bookkeeping, not pixels; generic users compile it in their
    // own crate at their level (3.3 KB at 3 in rp-today): held to size
    // (ADR-0005 rule 8, R427's class).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        frame: &Frame,
        area: Rect,
        c0: i32,
        (ring, back): (Texture, Texture),
        kinds: &Kinds,
        over: Over,
        layout: Layout,
    ) -> Result<(), Why> {
        let (_, mem) = self.two_d.parts();
        let Some(t) = self.three_d.as_deref_mut() else {
            return Err(Why::No3d);
        };
        let s = t.scene.as_mut().filter(|s| s.live).ok_or(Why::Scene)?;
        let (w, h) = (area.w, area.h);
        let texel = UV_ONE / RING as i32;
        let v0 = c0.rem_euclid(RING as i32) * texel;
        let wide = (0, i32::from(w) * texel);
        let cols = u32::from(w) / 8;
        let (rows, solid, band) = (layout.rows(), layout.solid(), layout.band());
        let bp = u32::from(layout.band_px);
        // The list only moved: the layers that follow it (the ring's two
        // and the bands, one after the other) read it from another row and
        // are the same in all else; the rest but the overlay stand still.
        let moves = rows..band + (8 * cols).div_ceil(bp) as usize;
        let now = (area, ring, back, layout);
        let fades = frame.fades(area);
        let same = t.compose.placed.take() == Some(now)
            && t.compose.fades == fades
            && s.r.slide(mem, moves, (v0, v0 + i32::from(h) * texel));
        for slot in if same { OVER..=OVER } else { 0..=OVER } {
            let c = slot.wrapping_sub(band) as u32;
            let d = match slot {
                BACK => Some(layer(w, h, back, wide, back_v(area))),
                _ if slot == rows => Some(layer(w, h, ring, wide, v0).over()),
                _ if slot == solid => Some(layer(w, h, ring, wide, v0)),
                _ if (FADES..OVER).contains(&slot) => {
                    fades[slot - FADES].map(|(r, dim)| fade(area, back, r, dim, slot == FADES))
                }
                // The overlay over its box, texel for pixel (R420).
                OVER => over.tex.map(|(tex, b)| {
                    let (x0, y0) = (i32::from(b.x), i32::from(b.y));
                    let u = (x0 * texel, (x0 + i32::from(b.w)) * texel);
                    moved(layer(b.w, b.h, tex, u, y0 * texel).over(), x0, y0)
                }),
                // The lit pieces: `place_lit`'s.
                _ if (LIT..LIT + layout.lits).contains(&slot) => continue,
                _ if slot > solid && c * bp < 8 * cols => {
                    // The band's first texel's centre: every pixel of a
                    // row reads it (a short last band alone).
                    let x0 = (bp * c) as i32;
                    let u = (2 * x0 + 1) * (texel / 2);
                    let bw = (w - x0 as u16).min(layout.band_px);
                    Some(moved(layer(bw, h, ring, (u, u), v0).over(), x0, 0))
                }
                _ => None,
            };
            s.r.set_quiet(mem, slot, d.as_ref())
                .map_err(|_| Why::RoomLayer)?;
        }
        t.compose.placed = Some(now);
        let st = &mut t.compose;
        let (ax, ay) = (i32::from(area.x), i32::from(area.y));
        let mut marked = r3d::Tiles::new();
        for d in frame.dirty() {
            let i = d.intersect(&area);
            if i.is_empty() {
                continue;
            }
            let r = r3d::TileRect::of_pixels(
                i32::from(i.x) - ax,
                i32::from(i.y) - ay,
                i32::from(i.right()) - ax,
                i32::from(i.bottom()) - ay,
                cols,
                u32::from(h) / 16,
            );
            marked.add_rect(r, cols);
        }
        let mut bare = [0u64; TILE_ROWS];
        for (b, [a, z, _]) in bare.iter_mut().zip(kinds) {
            *b = z & !a;
        }
        // Tiles under the overlay are never left alone as bare (R420).
        if let Some((_, b)) = over.tex {
            let cols_mask = ((1u64 << (b.w / 8)) - 1) << (b.x / 8);
            for row in bare
                .iter_mut()
                .skip(usize::from(b.y / 16))
                .take(usize::from(b.h / 16))
            {
                *row &= !cols_mask;
            }
        }
        // A fade that came, went or grew: its tiles again.
        let was = core::mem::replace(&mut st.fades, fades);
        for (a, b) in was.iter().zip(&fades).filter(|(a, b)| a != b) {
            for (r, _) in [a, b].into_iter().flatten() {
                let r = r.intersect(&area);
                let (x, y) = (i32::from(r.x) - ax, i32::from(r.y) - ay);
                s.r.invalidate(x, y, i32::from(r.w), i32::from(r.h));
            }
        }
        if let Some(r) = over.redo {
            s.r.invalidate(
                i32::from(r.x),
                i32::from(r.y),
                i32::from(r.w),
                i32::from(r.h),
            );
        }
        // Every marked tile is drawn, a bare one too (R471, run today-0014
        // and today-0015 on the X51v: a bare tile skipped because the last
        // frame had it bare kept the other screen's older pixels when the
        // render went to the screen it hadn't the frame before, a strip of
        // a sheet left where the backdrop was; 33 of 20,400 tiles read back.
        // The skip had saved 377 tiles of ~101,000: 0.4%).
        s.r.invalidate_tiles(&marked);
        // (counted a row at a time: tile by tile it was ~1 ms a frame)
        for (ty, k) in kinds.iter().enumerate().take(usize::from(h / 16)) {
            let on = marked.row(ty as u32, cols);
            for (n, m) in st.stats.tiles.iter_mut().zip(kind_masks(k)) {
                *n += (m & on).count_ones();
            }
        }
        st.last = Some((area, bare));
        st.stats.frames += 1;
        Ok(())
    }
}

#[cfg(test)]
mod slices {
    use super::*;

    /// No pass copies more than [`BACK_SLICE`] rows of the backdrop, and
    /// the passes end with all of it there: whole, each copy held the loop
    /// ~40 ms just as a list's window had landed (today-0132).
    #[test]
    fn a_backdrop_is_brought_whole_a_slice_a_pass() {
        for area in [
            Rect::new(0, 88, 480, 496),
            Rect::new(0, 87, 480, 33),
            Rect::new(8, 120, 464, 2),
        ] {
            let mut held = None;
            let mut passes = 0;
            while !held.is_some_and(|h| back_lacks(Some(h), area).0.iter().all(|(a, b)| a >= b)) {
                let part = back_slice(held, area);
                let (lacks, now) = back_lacks(held, part);
                let rows: u16 = lacks.iter().map(|(a, b)| b.saturating_sub(*a)).sum();
                assert!(0 < rows && rows <= BACK_SLICE + 1, "{area:?}: {rows} rows");
                held = Some(now);
                passes += 1;
                assert!(passes <= area.h / BACK_SLICE + 2, "{area:?} never ends");
            }
        }
    }

    /// One holding other columns, or rows further down, starts at the top.
    #[test]
    fn a_backdrop_of_another_area_starts_again() {
        let area = Rect::new(0, 88, 480, 496);
        let first = Rect::new(0, 88, 480, BACK_SLICE);
        assert_eq!(back_slice(Some(Rect::new(8, 88, 464, 64)), area), first);
        assert_eq!(back_slice(Some(Rect::new(0, 300, 480, 64)), area), first);
        assert_eq!(back_slice(Some(first), area).h, 2 * BACK_SLICE);
    }
}
