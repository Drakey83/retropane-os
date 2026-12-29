//! The graphics service (ADR-0030; ADR-0026 D6): the one owner of the
//! 2700G's 2D engine and 3D core.
//!
//! - **One queue** (G2): one job at a time, a 2D frame or a 3D render; a 3D
//!   render waits for the 2D engine to be idle, a 2D frame for the 3D
//!   render in flight.
//! - **Resets coordinated:** a 3D recovery resets the whole MBX, so the 2D
//!   engine's stream restarts after it; the 3D clock goes off when idle.
//! - **Clients get handles, not addresses** (G3): a client's textures are
//!   blocks from the 2700G memory pool (ADR-0027) under its quota; its
//!   quads name them by handle, so a client can only ever point the GPU at
//!   its own memory. Refusals are reported, nothing is evicted.
//! - **One 3D scene** (a renderer drives the core at a time), owned by one
//!   client, with **its own area of the screen** (G1, option A, the vote),
//!   the scene redrawing the tiles 2D drew over.
//! - **The 3D core draws only into screen 0, with screen 0 on screen**
//!   (C71, the ruling R-B, 2026-10-29; ADR-0034 amendment P, P1 = C):
//!   screen 0 lies inside the safe region, screen 1 outside it as 2D's back
//!   picture. 2D frames with no scene open flip between the two as ever.
//!   With a scene open, 2D's changes reach screen 0 (on screen) only by a
//!   copy behind the scan, and never over the scene's area (R110 run 3 on
//!   the X51v: copied as they landed, 2D's layer showed over the scene for
//!   a refresh or two every frame): where 2D drew under the area, screen 1
//!   first takes the scene's area from screen 0, so the copy changes
//!   nothing there; 2D under an opaque scene never makes it draw again
//!   (under a translucent one it does). The scene renders into screen 0 on
//!   screen, and its area is copied back into screen 1.
//! - **Tear-free 3D frames** (R20, ADR-0034 P1 = C with the fallback,
//!   "Option 1", 2026-10-29): each scene frame is planned from its recent
//!   render times (`rp_mbx3d_render::scan::Schedule`) on the display's
//!   measured scan (R111). One the scan can lead (a top-down order, times
//!   that fit) starts on screen 0 at a line inside its window, behind the
//!   scan. One it can't (no history, a spike, a checkerboard, too long)
//!   renders into screen 1 while screen 0 is shown, and the 2D engine copies
//!   its area into screen 0 behind the scan, planned like a render from the
//!   copies' own measured times (the ruling 2026-10-29: no flip, so the 3D
//!   core is free once the copy ends; on since GC2DF on the X51v: 0 torn
//!   refreshes where the blanking start and option 1 tore every frame, the
//!   ruling 2026-10-29). Before any copy has been timed (or with the copy
//!   switched off) the frame is **held**, never started where it would tear:
//!   its 2D part is shown, the scene's area keeps its last picture, and the
//!   scene renders on a later frame.
//!
//! A library now (G4), used in one process; the display driver host's once
//! IPC can move pages (ADR-0016).

#![cfg_attr(not(test), no_std)]
#![cfg_attr(target_os = "none", feature(optimize_attribute))]
#![forbid(unsafe_code)]

use rp_draw::{Frame, MAX_DIRTY, Rect, Renderer as _};
use rp_drv_mbx_display::{pll, reg as dreg};
use rp_hal_api::RegisterBus;
use rp_mbx_render::{LocalMem, Mbx2dRenderer};
use rp_mbx3d_render::scan::{self, Scan, Schedule};
use rp_mbx3d_render::{
    self as r3d, AlphaTest, Clock, Depth, Draw, Paint, Picture, Point, Poll, Target, Texture,
};
use rp_vram_map::Pool;

pub mod compose;
mod fade;
mod film;
mod fly;
pub mod glide;
#[cfg(any(test, feature = "host"))]
pub mod host;
mod layer;
pub mod question;
pub mod route;
pub mod slide;
pub use fade::{FADE_US, NoFade, alpha_at};
pub use fly::{FLY_US, risen};

/// The words [`Graphics::lend`] keeps the screen shown in.
pub const SHOWN_WORDS: usize = rp_mbx_render::SCREEN_BYTES / 4;

/// What [`Graphics::lend`] kept for [`Graphics::take_back`].
#[derive(Clone, Copy, Debug)]
pub struct Lent {
    display: rp_drv_mbx_display::handback::Kept,
    shown: bool,
}
pub use layer::{Commits, LayerState, PICTURES, Source, Window};

/// Clients at once.
pub const CLIENTS: usize = 8;
/// Blocks (textures) at once, all clients together.
pub const BLOCKS: usize = 64;

/// A client of the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientId(u8);

/// A client's block of 2700G memory: meaningful only to that client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    slot: u16,
    generation: u16,
}

/// Why a request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The other engine (or this one) has work in flight: poll first.
    Busy,
    /// No such client, or no room for another.
    NoClient,
    /// Over the client's quota.
    Quota,
    /// The pool (or the block table) is full.
    NoMemory,
    /// Not one of this client's blocks.
    BadHandle,
    /// The 3D scene is another client's, or none is open.
    NotYourScene,
    /// The program gave the service no 3D state ([`ThreeD`]): it draws 2D
    /// only.
    No3d,
    /// Refused by the 3D renderer.
    Scene(r3d::Error),
    /// A page layer window that can't be shown: odd or empty, off the
    /// screen, outside its picture, or a start off the plane's 16-byte grid.
    BadWindow,
    /// The page layer and a 3D scene at once (ADR-0034 amendment P rules 2
    /// and 4: the layer's pictures lie outside the safe region).
    LayerAnd3d,
}

/// How a quad is filled, its texture by handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// One colour.
    Flat(u32),
    /// A colour per corner.
    Gouraud([u32; 4]),
    /// One of the client's textures.
    Texture {
        /// The client's handle for it.
        tex: Handle,
        /// Coordinates per corner (16.16).
        uv: [(i32, i32); 4],
        /// Colour the texels are multiplied by, where the picture has an
        /// alpha (an opaque one isn't tinted: [`Fill::Projected`] is).
        tint: u32,
        /// Across: `rp_mbx3d_render::address`.
        u_mode: u32,
        /// Down.
        v_mode: u32,
        /// Bilinear filtering (smooth when scaled), or point sampling.
        linear: bool,
    },
    /// One of the client's textures seen in perspective (R491, the
    /// carousel's ring): `rp_mbx3d_render::Paint::Projected`.
    Projected {
        /// The client's handle for it.
        tex: Handle,
        /// Coordinates per corner (16.16).
        uv: [(i32, i32); 4],
        /// Colour per corner the texels are multiplied by.
        tints: [u32; 4],
        /// Each corner's `1/w` (`rp_mbx3d_render::projected_rhw`).
        rhw: [u32; 4],
    },
}

/// A picture the service can take a page's rows from
/// ([`Service::copy_rows_into`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// The screen shown now.
    Shown,
    /// The kept screen (R191: Today's last picture), if it holds one.
    Kept,
}

impl Fill {
    /// The whole of `tex`, once, untinted, clamped.
    #[must_use]
    pub const fn texture(tex: Handle) -> Self {
        Self::Texture {
            tex,
            uv: [
                (0, 0),
                (r3d::UV_ONE, 0),
                (r3d::UV_ONE, r3d::UV_ONE),
                (0, r3d::UV_ONE),
            ],
            tint: 0xFFFF_FFFF,
            u_mode: r3d::address::CLAMP,
            v_mode: r3d::address::CLAMP,
            linear: false,
        }
    }
}

/// A client's quad: [`Draw`] with its texture by handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quad {
    /// Top left, top right, bottom right, bottom left (1/16 pixel).
    pub corners: [Point; 4],
    /// Its fill.
    pub fill: Fill,
    /// Blend factors, or opaque.
    pub blend: Option<(u32, u32)>,
    /// A depth test, or none.
    pub depth: Option<Depth>,
    /// An alpha test (cut-out shapes), or none.
    pub alpha: Option<AlphaTest>,
}

impl Quad {
    /// A `w` x `h` pixel rectangle at `(x, y)`.
    #[must_use]
    pub const fn rect(x: i32, y: i32, w: i32, h: i32, fill: Fill) -> Self {
        let d = Draw::rect(x, y, w, h, Paint::Flat(0));
        Self {
            corners: d.corners,
            fill,
            blend: None,
            depth: None,
            alpha: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ClientRec {
    live: bool,
    quota: u32,
    used: u32,
}

#[derive(Clone, Copy, Debug)]
struct Block {
    owner: u8,
    generation: u16,
    tex: Option<Texture>,
    /// Bytes held when fewer than the texture declares (a picture read in
    /// place: only its rows), else 0.
    held: u32,
}

const NO_BLOCK: Block = Block {
    owner: 0,
    generation: 0,
    tex: None,
    held: 0,
};

/// Words to or from a texture ([`Graphics::texture_words`]).
pub enum Words<'a> {
    /// Read the texture's words into these.
    Read(&'a mut [u32]),
    /// Write these into the texture.
    Write(&'a [u32]),
}

/// The 3D scene: its owner, its renderer, its area of the screen.
struct Scene {
    owner: u8,
    r: r3d::Renderer,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    /// Its renderer's core resets already passed on to the 2D engine.
    resets: u32,
    /// Open; closed, the renderer's room is kept for the next scene
    /// (its renderer made again in place: R414, no 6 KiB renderer on the
    /// stack of the frame that opens it).
    live: bool,
}

/// Tests: run on the 2D renderer just before a copy between the screens.
#[cfg(test)]
type CopyHook<R, M> = fn(&mut Mbx2dRenderer<R, M>);

/// The job in flight (one at a time, G2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    None,
    /// A 2D frame, its flip held for the 3D area.
    TwoD,
    /// A 2D frame (no scene) done, its flip waiting for the scan to near
    /// the blanking (R115): queued since `since` (the service's clock).
    /// `posted`: handed to the chip as a register list then (R610), which
    /// makes it at line 643 by itself.
    Flip {
        since: u32,
        posted: Option<u32>,
    },
    /// The 3D area waiting to start on screen 0, on screen, behind the scan
    /// at a scan line in `from..=to`. `prepared`: its lists written already
    /// (else written at the start: the core needed setting up).
    Armed {
        from: u32,
        to: u32,
        prepared: bool,
    },
    /// The 3D area rendering into screen 0, on screen (C71 ruling R-B);
    /// then the area carried into screen 1.
    ThreeD,
    /// R20's fallback: the 3D area rendering into screen 1 while screen 0
    /// is shown; `held`: 2D's frame is held in screen 1 (its changes go
    /// into screen 0 with the area). The copy starts at a line in
    /// `from..=to`.
    Aside {
        held: bool,
        from: u32,
        to: u32,
    },
    /// 2D's changes, held in screen 1 (its scene area made current),
    /// waiting to be copied into screen 0 (on screen) behind the scan at a
    /// line in `from..=to`.
    Copy2d {
        from: u32,
        to: u32,
    },
    /// The fallback's copy into screen 0 (on screen) behind the scan,
    /// waiting for a line in `from..=to`.
    Copy {
        held: bool,
        from: u32,
        to: u32,
    },
    /// The planes going back to one before a frame that needs them (an
    /// opening in depth or the look's fade ended part-way), waiting for the
    /// flip lines ([`Graphics::planes_clear`]).
    Clear,
    /// A commit's 2D frame drawing ([`Graphics::frame_commit`]): once it
    /// lands it is kept aside (`aside`) or flipped with the layer.
    Commit {
        aside: bool,
    },
    /// A 2D frame being composed into a picture at `at`
    /// ([`Graphics::compose_into`]).
    Compose {
        at: u32,
    },
}

/// How the 3D frames started (R20), for the logs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Starts {
    /// On screen 0 behind the scan (C).
    pub behind: u32,
    /// Held: no tear-free start yet (no copy timed, or the copy off).
    pub held: u32,
    /// Into screen 1, then copied into screen 0 behind the scan.
    pub screen1: u32,
    /// Of those, with the divide-1 cures (R119/R121).
    pub screen1_cured: u32,
    /// Frames of a steady scene that outran the band they were planned
    /// for (seen still rendering past its slow side): each may have torn
    /// for a refresh, and puts the spike rule back for [`rp_mbx3d_render::scan::GUARD`] frames.
    pub outran: u32,
    /// Frames on screen 0 whose carry into screen 1 was put off.
    pub carries_put_off: u32,
    /// The scan line the last frame on screen 0 started on.
    pub last_line: Option<u32>,
    /// The scan line the last fallback copy started on.
    pub last_copy_line: Option<u32>,
    /// The window the last frame on screen 0 was planned to start in.
    pub last_window: Option<(u32, u32)>,
    /// When the last render started (the service's clock, us), on either
    /// screen.
    pub last_start_us: Option<u32>,
    /// The last render's time as the service learned it: when its poll
    /// saw it done (an upper bound: the poll looks once the predicted time
    /// has come), us.
    pub last_render_us: Option<u32>,
    /// Renders seen done by where they rendered (K9: on the die, screen 0
    /// behind the scan, against screen 1 in SDRAM): each path's summed
    /// time (us, at the poll that saw it done) and count.
    pub render_by_target: [(u32, u32); 2],
    /// K9: each wait of an aside frame's copy for its window (a copy
    /// started at the first wait counts one; each window missed one more).
    pub copy_waits: u32,
    /// K9: frames whose 2D part and scene went aside and were copied
    /// together (the ruling 2026-10-29), and that 2D part's pixels.
    pub with_2d: (u32, u32),
    /// K9: the last such frame's 2D rectangles (the first two) and the
    /// scene's area.
    pub with_2d_last: [Rect; 3],
    /// K9's render cost by tile kind: each list render's time (us) and the
    /// tiles it drew by kind (content, banded, opaque, bare), the last 32
    /// (ring at `costs_n`), for a least-squares fit offline.
    pub costs: [(u32, [u16; 4]); 32],
    /// How many renders `costs` has seen (its next place, mod 32).
    pub costs_n: u32,
    costs_seen: [u32; 4],
    /// The window (scan lines) the last aside frame's copy waited for.
    pub copy_window: (u16, u16),
    /// The scan line when 2D's changes were last copied into screen 0
    /// while it was shown (a frame with 3D work).
    pub last_2d_line: Option<u32>,
    /// 2D's changes beside a scene copied into screen 0 behind the scan.
    pub two_d_behind: u32,
    /// ... copied at once (no copy timed yet: may tear).
    pub two_d_now: u32,
    /// 2D flips that waited for the blanking without the CPU (R115).
    pub flips_waited: u32,
    /// ... of them, flipped more than a refresh after they were ready (the
    /// caller polled too late for the blanking it was due at).
    pub flips_slipped: u32,
    /// 2D frames (no scene) flipped because their change was over
    /// `COPY_MAX_PX` (R115 part 2).
    pub flips_large: u32,
    /// ... because no copy had a window (no copy timed, an unmeasured
    /// display clock, or no tear-free start).
    pub flips_no_window: u32,
    /// The scan line when the last of those was decided (R115's chase of
    /// the windowless copies, 2026-10-30).
    pub last_no_window_line: Option<u32>,
    /// While an app opens or closes in depth: copies into the screen
    /// shown, and 3D frames drawn into it (R489's stop rule: whether a
    /// frame composed mid-opening ever lands on the shown screen, under
    /// the planes' picture of the screen before).
    pub shown_mid_depth: u32,
    /// Looks at a 2D frame that found the engine still at it (V17: about
    /// one per 200 us of each frame when polled, a missed wake's when its
    /// end comes on the interrupt line).
    pub two_d_looks: u32,
    /// Of `flips_waited`, those the chip made itself (R610).
    pub flips_posted: u32,
    /// Posted flips the display never took, written by the CPU two
    /// refreshes later (the first ends the posting).
    pub flips_refused: u32,
}

/// How a scene frame starts (R20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    /// On screen 0 behind the scan, at a line in `from..=to`.
    Screen0 { from: u32, to: u32 },
    /// Into screen 1, copied into screen 0 from a line in `from..=to`.
    Screen1 { from: u32, to: u32 },
    /// Not started: no tear-free way yet (2026-10-29).
    Hold,
}

/// The divide-1 cures' setting ([`Graphics::sdram_cures`],
/// [`Graphics::sdram_cures_by_clock`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cures {
    /// By the 2700G's rung at each render (the default).
    ByClock,
    /// Held on.
    On,
    /// Held off.
    Off,
}

/// What [`Graphics::poll`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing in flight.
    Idle,
    /// Not done: poll again at this time (microseconds, the clock's).
    Wait(u32),
    /// The frame is on screen.
    Shown,
    /// The frame is on screen, but the 3D render hung, or a copy between
    /// the screens stalled the 2D engine, and was recovered: the area is
    /// stale until the next frame (which redraws it all). Each stalled copy
    /// is counted ([`Graphics::copy_stalls`]).
    Recovered,
}

/// The scan line a posted flip has surely landed by (taken at 643).
const POSTED_BY: u32 = 644;

/// The lines a few plane writes may begin on, for [`Graphics::reach_line`]
/// (past 644: the next refresh's; `rp_drv_mbx_display::flip_start`).
const FLIP_LINES: (u32, u32) = (rp_drv_mbx_display::FLIP_FROM, scan::X51V_60HZ.total + 1);

/// How long to wait before looking at the 2D engine again (it has no
/// prediction; a full-screen 2D frame takes milliseconds).
const TWO_D_POLL_US: u32 = 200;
/// The same when the engine's end wakes the caller itself (V17,
/// `Mbx2dRenderer::end_on_line`): only what a missed interrupt could cost.
const TWO_D_LINE_US: u32 = 2_000;
/// How long before the blanking a 2D flip waits on the CPU (R115, approval
/// 2026-10-30 on `docs/research/sheets/r115-flip-without-waiting.md`): the flip
/// waits for the blanking without the CPU until then, and the rest (at most this)
/// on it. One pass of `rp-today`'s loop as it samples the pen (~2 ms a sample,
/// `PEN_DOWN_SLEEP_MS`'s note) plus a margin, so a caller polling once a pass
/// still meets the blanking.
const FLIP_LEAD_US: u32 = 2_200;
/// A refresh at 60 Hz (645 lines of R111's 25,687 ns), us: a flip later
/// than this after it was ready slipped a blanking.
const REFRESH_US: u32 = 16_569;
/// The largest 2D change (no scene) copied into the shown screen rather
/// than flipped (R115 part 2): a quarter of the screen, whose copy takes
/// ~0.6-1.6 ms (a whole screen's 2.5-6.3 ms, scene-0008) and whose window
/// is wide; anything larger flips.
const COPY_MAX_PX: u32 = 480 * 640 / 4;
/// A copy this many pixels or more is timed into the copies' schedule
/// (an eighth of the screen: smaller ones are mostly the blit's own cost,
/// which would overstate the per-pixel time a big copy is planned with).
const TIMED_COPY_PX: u32 = scan::SCREEN_PX / 8;

/// The service's 3D state: the scene and the texture blocks (about 5 KiB).
/// Kept by the program and lent to the service only by programs that use
/// 3D, so a 2D-only one (the Today screen) doesn't carry it (stack audit,
/// 2026-10-17: it was 5 of the 5.4 KiB of `Graphics`, all unused there).
pub struct ThreeD {
    scene: Option<Scene>,
    blocks: [Block; BLOCKS],
    /// The 3D compose of moving lists (R414, [`compose`]).
    compose: compose::State,
    /// The glass behind a slid list's rows (R524, [`slide`]).
    slide: slide::Glasses,
}

impl ThreeD {
    /// No scene, no textures.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            scene: None,
            blocks: [NO_BLOCK; BLOCKS],
            compose: compose::State::NEW,
            slide: slide::Glasses::NEW,
        }
    }

    /// [`Self::new`] made straight into `slot`: made on the stack and
    /// moved, the 7.5 KB of blocks took a 7.6 KB frame at the image's start
    /// (`cargo xtask stacks`, P6).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, ThreeD {
            scene: None,
            blocks: @each NO_BLOCK,
            compose: compose::State::NEW,
            slide: slide::Glasses::NEW,
        })
    }
}

impl Default for ThreeD {
    fn default() -> Self {
        Self::new()
    }
}

/// The user of the 2D engine and the 3D core. It borrows the 2D renderer
/// (5-6 KiB) and the 3D state rather than holding them: moving one into the
/// other put both on a test image's stack at once and overflowed it
/// (`rp-today` in the emulator, 2026-10-15); a test keeps this struct small.
pub struct Graphics<'a, R, M> {
    two_d: &'a mut Mbx2dRenderer<R, M>,
    three_d: Option<&'a mut ThreeD>,
    /// The 3D compose's RAM ([`Self::lend_rows`]).
    rows: Option<&'a mut [u32]>,
    pool: Pool,
    clients: [ClientRec; CLIENTS],
    job: Job,
    copy_stalls: u32,
    /// K9: an app's window opening (the shell says so each frame): the
    /// moving list's 3D compose waits until it lands ([`compose::Why::Depth`]).
    pub(crate) opening: bool,
    /// R20: the scene's recent render times.
    sched: Schedule,
    /// R20: recent copy times between the screens, per whole screen.
    copies: Schedule,
    /// R571: the open scene's frames are alike ([`Self::scene_steady`]).
    steady: bool,
    /// The open scene's next frame is being set beside its render
    /// ([`Self::scene_beside`]).
    beside: bool,
    /// Frames still planned by the spike rule after one outran its band.
    spike_guard: u8,
    /// The slow side of the band the frame in flight on screen 0 was
    /// planned for, us (0: none, or not a steady plan).
    planned_slow: u32,
    /// Screen 1's copy of the scene's area is behind screen 0's (a steady
    /// scene's frame on screen 0, its carry put off).
    carry_due: bool,
    /// R20's fallback into screen 1 allowed (screen 1's soak passed).
    screen1_3d: bool,
    /// R524: a moving list slid on the page layer ([`Self::set_slide_lists`]).
    pub(crate) slide: slide::Slide,
    /// R116: the next scene's parameter memory on die (spilling to SDRAM
    /// if a frame's lists outgrow it), else in SDRAM.
    lists_on_die: bool,
    /// R119/R121: the divide-1 cures on renders into screen 1 (SDRAM):
    /// by the clock (the default) or held on or off.
    sdram_cures: Cures,
    /// The client allowed to read back the whole screen (audit C99:
    /// `Graphics::grant_readback`).
    readback: Option<ClientId>,
    /// The client whose screen the kept picture holds
    /// ([`Graphics::keep_screen`]): only it may start a frame from it.
    kept_owner: Option<u8>,
    /// The next [`Graphics::frame`] or [`Graphics::frame_commit`] starts
    /// from the kept picture ([`Graphics::seed_next_frame`]); taken by that
    /// call whether it draws or not.
    seed: bool,
    /// Counts the times the 2700G's memory was lent out and taken back
    /// ([`Self::memory_epoch`]).
    epoch: u32,
    starts: Starts,
    /// The page layer (ADR-0034 C4 as changed, L2).
    layer: layer::LayerRec,
    commits: Commits,
    /// The video plane is a film's ([`Self::lend_plane`]).
    plane_lent: bool,
    /// ... or is asked for.
    plane_wanted: bool,
    /// The look's cross-fade (R442 L4, [`Self::fade_begin`]).
    fade: Option<fade::Fade>,
    /// The card it carries (R1197), and the picture that fades.
    fly: Option<fly::Fly>,
    faded: usize,
    fade_steps: u32,
    /// Tests: the copy (1 = the next) before which the hook runs (it makes
    /// the model engine stall).
    #[cfg(test)]
    before_copy: Option<(u8, CopyHook<R, M>)>,
}

impl<'a, R: RegisterBus, M: LocalMem> Graphics<'a, R, M> {
    /// The service over the 2D renderer (which holds the register window
    /// and memory, its flips held for the 3D area), the pool, and the 3D
    /// state if the program uses 3D (without it, 3D requests are refused
    /// with [`Error::No3d`] and frames are 2D only).
    pub fn new(
        two_d: &'a mut Mbx2dRenderer<R, M>,
        pool: Pool,
        three_d: Option<&'a mut ThreeD>,
    ) -> Self {
        two_d.hold = true;
        Self {
            two_d,
            three_d,
            rows: None,
            pool,
            clients: [ClientRec::default(); CLIENTS],
            job: Job::None,
            copy_stalls: 0,
            opening: false,
            sched: Schedule::new(),
            copies: Schedule::new(),
            steady: false,
            beside: false,
            spike_guard: 0,
            planned_slow: 0,
            carry_due: false,
            screen1_3d: true,
            lists_on_die: true,
            slide: slide::Slide::default(),
            sdram_cures: Cures::ByClock,
            readback: None,
            kept_owner: None,
            seed: false,
            starts: Starts {
                behind: 0,
                held: 0,
                screen1: 0,
                screen1_cured: 0,
                outran: 0,
                carries_put_off: 0,
                last_line: None,
                last_copy_line: None,
                last_window: None,
                last_start_us: None,
                last_render_us: None,
                render_by_target: [(0, 0); 2],
                copy_waits: 0,
                with_2d: (0, 0),
                with_2d_last: [Rect::new(0, 0, 0, 0); 3],
                costs: [(0, [0; 4]); 32],
                costs_n: 0,
                costs_seen: [0; 4],
                copy_window: (0, 0),
                last_2d_line: None,
                two_d_behind: 0,
                two_d_now: 0,
                flips_waited: 0,
                flips_slipped: 0,
                flips_large: 0,
                flips_no_window: 0,
                last_no_window_line: None,
                shown_mid_depth: 0,
                two_d_looks: 0,
                flips_posted: 0,
                flips_refused: 0,
            },
            layer: layer::LayerRec::default(),
            commits: Commits::default(),
            plane_lent: false,
            plane_wanted: false,
            fade: None,
            fly: None,
            faded: 0,
            fade_steps: 0,
            epoch: 0,
            #[cfg(test)]
            before_copy: None,
        }
    }

    /// Copies between the screens that stalled the 2D engine (C71 ruling
    /// R-B's two copies): each frame it hit was reported
    /// [`Step::Recovered`].
    #[must_use]
    pub const fn copy_stalls(&self) -> u32 {
        self.copy_stalls
    }

    /// R20's fallback into screen 1 on or off: scene frames the scan can't
    /// lead render into screen 1 (outside the safe region) while screen 0
    /// is shown, then are copied into screen 0 behind the scan. On (the
    /// ruling 2026-10-29 after GC2DF on the X51v; screen 1's soak, GC2DE,
    /// passed at 149.50 / 2, ADR-0035); off (a clock whose soak hasn't
    /// passed), such frames are held.
    pub fn allow_screen1_3d(&mut self, on: bool) {
        self.screen1_3d = on;
    }

    /// Client `c`'s open scene draws frames that are alike from here
    /// (`on`: the same quads, moved a little, over an opaque background;
    /// the carousel's ring), or no longer. Rule 0 (R571; Dell flips two
    /// pictures, R20 planned every frame for one twice as long as the
    /// last and copied each into screen 1 as it landed): alike, a frame is
    /// planned from [`Schedule::band_steady`], so a render near a refresh
    /// long starts behind the scan every refresh, watched against its
    /// plan ([`Starts::outran`]); and its area is carried into screen 1
    /// only when something next needs it there (the copy, 2.3-5.7 ms of
    /// the 2D engine a frame on the X51v, was the difference between one
    /// refresh a frame and two).
    pub fn scene_steady(&mut self, c: ClientId, on: bool) {
        if self.open().is_some_and(|s| s.owner == c.0) {
            self.steady = on;
        }
    }

    /// Client `c`'s next scene frame set beside its last one's render, from
    /// here to [`Self::scene_made`]: [`Self::set`] is taken while the core
    /// draws, every word kept in RAM until the render ends (R824's way for
    /// lists, here for the ring and the switcher: on the X51v their frames
    /// took a 14.5 ms render and then 2.5 to 4.4 ms of CPU with the core
    /// idle, 40 to 51 fps under the finger where 16.6 ms is the panel's
    /// 60: today-0273). `false`, nothing changed, unless `c`'s steady scene
    /// is what the core is drawing on the shown screen.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn scene_beside(&mut self, c: ClientId) -> bool {
        self.beside = self.steady
            && self.job == Job::ThreeD
            && self.open().is_some_and(|s| s.owner == c.0)
            && self.two_d.parts().1.hold();
        self.beside
    }

    /// The frame set since [`Self::scene_beside`] is whole: its lists made
    /// too, so that only its start is left for [`Self::frame`].
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn scene_made<C: Clock>(&mut self, clock: &mut C) {
        if !core::mem::take(&mut self.beside) {
            return;
        }
        let safe = self.two_d.screens()[0];
        let (e, mem) = self.two_d.parts();
        if let Some(s) = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))
        {
            // (the core looked at on either side, so the plan learns when
            // the render ended, not when this did)
            s.r.glance(&mut e.regs, clock);
            let target = Self::target(s, safe);
            // (refused: they are made as the frame is handed in)
            let _ = s.r.prepare(&mut e.regs, mem, clock, target);
            s.r.glance(&mut e.regs, clock);
        }
        mem.unhold();
    }

    /// Whether what was set beside a render is still there now that it has
    /// ended; `false` (more words than their room) means every quad is to
    /// be set again.
    pub fn scene_kept(&mut self, c: ClientId) -> bool {
        self.scene(c).is_ok_and(|s| !s.r.take_lost())
    }

    /// Screen 1's copy of the scene's area brought level with screen 0's
    /// (the carry a steady scene's frames put off), with the 3D core and
    /// the 2D engine idle; `false` if the copy stalled (the scene is then
    /// drawn whole by its next frame).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn settle_carry<C: Clock>(&mut self, clock: &mut C) -> bool {
        if !core::mem::take(&mut self.carry_due) {
            return true;
        }
        let Some(area) = self.open().map(|s| Rect::new(s.x, s.y, s.w, s.h)) else {
            return true;
        };
        let [safe, other] = self.two_d.screens();
        let ok = self.copy_screens(other, safe, &[area], clock);
        if !ok && let Some(s) = self.open_mut() {
            s.r.invalidate_all();
        }
        ok
    }

    /// R524, the switch (2026-12-16: the user drags the same list both ways
    /// and picks): a moving list slid on the page layer, its rows drawn once
    /// into a picture the display moves, where it can be; else (the default)
    /// composed as before. A slide going on is handed back at its next
    /// frame.
    pub fn set_slide_lists(&mut self, on: bool) {
        self.slide.on = on;
    }

    /// R524: the service's time on slid frames, us: planning, the rows,
    /// the commit, and of that the backdrop behind.
    #[must_use]
    pub fn slide_took(&self) -> [u32; 9] {
        self.three_d.as_deref().map_or([0; 9], |t| t.slide.took)
    }

    /// R524: the slid frames' 2D parts summed: rectangles, blits, pixels
    /// copied, blended, text, converted, and waits.
    #[must_use]
    pub fn slide_two_d(&self) -> [u32; 7] {
        self.three_d.as_deref().map_or([0; 7], |t| t.slide.two_d)
    }

    /// The slides so far (R524).
    #[must_use]
    pub const fn slide_stats(&self) -> slide::SlideStats {
        self.slide.stats
    }

    /// Where the next scene keeps its 3D lists (R116, the pick C
    /// 2026-10-29): on die (the default: the first 704 KiB are faster
    /// memory, R23T; ~0.31 ms a render saved), in the video band's place,
    /// which the display doesn't read while the 3D core draws; off (in
    /// SDRAM) for a program that shows the video band with a scene open.
    /// Takes effect at the next `open_scene`.
    pub fn lists_on_die(&mut self, on: bool) {
        self.lists_on_die = on;
    }

    /// Holds the divide-1 cures on R20's fallback renders into screen 1
    /// (SDRAM) on or off whatever the clock: the underlay (R118/R119) and
    /// the alpha-0 overlay (R121, the pick 2026-10-30 over R120's speed
    /// switch). Renders into screen 0 (on die) never take them (the
    /// overlay would cost ~3 ms there). For comparisons (`rp-scene`'s
    /// phases); [`Self::sdram_cures_by_clock`] is the default. Switching
    /// redraws nothing (the picture is the same).
    pub fn sdram_cures(&mut self, on: bool) {
        self.sdram_cures = if on { Cures::On } else { Cures::Off };
    }

    /// The divide-1 cures by the clock (the default; ADR-0035 amendment
    /// proposed 2026-11-06): each render into screen 1 takes them when the
    /// 2700G's rung, read from its registers at that render, has the cores
    /// at divide 1 above 74.75 MHz (`Rung::needs_sdram_cures`); at divide
    /// 2 and below, and on die, never. At 143.00 / 1 with the display
    /// scanning out, renders into SDRAM with both were right 32,592 times
    /// in an hour (gpubench-0241). Device proof of the switch by clock is
    /// owed (`docs/research/sheets/divide1-cures-by-clock.md`).
    pub fn sdram_cures_by_clock(&mut self) {
        self.sdram_cures = Cures::ByClock;
    }

    /// Whether the next render into screen 1 takes the divide-1 cures.
    fn screen1_cures(&mut self) -> bool {
        match self.sdram_cures {
            Cures::On => true,
            Cures::Off => false,
            Cures::ByClock => rp_drv_mbx_display::clock::Rung::now(&mut self.two_d.parts().0.regs)
                .needs_sdram_cures(),
        }
    }

    /// Times the open scene's lists outgrew the on die and moved to SDRAM.
    #[must_use]
    pub fn list_spills(&self) -> u32 {
        self.open().map_or(0, |s| s.r.spills())
    }

    /// A frame is in flight ([`Self::poll`] has work to drive, and
    /// [`Self::frame`] would be refused as busy): a caller with a new frame
    /// lets it wait a pass instead of spinning on `poll` (R115).
    #[must_use]
    pub fn busy(&self) -> bool {
        self.job != Job::None
    }

    /// What the engine is busy with, for the run log's held frames (K9):
    /// 0 none, 1 a 2D frame, 2 its flip, 3 the 3D area armed, 4 a 3D
    /// frame, 5 aside, 6 a copy, 7 a commit, 8 the compose.
    #[must_use]
    pub const fn job_kind(&self) -> u8 {
        match self.job {
            Job::None => 0,
            Job::TwoD => 1,
            Job::Flip { .. } | Job::Clear => 2,
            Job::Armed { .. } => 3,
            Job::ThreeD => 4,
            Job::Aside { .. } => 5,
            Job::Copy { .. } | Job::Copy2d { .. } => 6,
            Job::Commit { .. } => 7,
            Job::Compose { .. } => 8,
        }
    }

    /// How the 3D frames started so far (R20).
    #[must_use]
    pub const fn starts(&self) -> Starts {
        self.starts
    }

    /// The band of recent copy times, per whole screen, us (`None`: none
    /// timed yet), for the device run's log.
    #[must_use]
    pub fn copy_times(&self) -> Option<(u32, u32)> {
        self.copies.band()
    }

    /// K9: whether an app's window is opening (the shell's
    /// `opening_app`, said before each frame): the moving list's 3D
    /// compose waits until it lands.
    pub fn set_opening(&mut self, on: bool) {
        self.opening = on;
    }

    /// The band of render times the next 3D frame is planned for, us
    /// (`Schedule::band`: the fastest recent render x 4/5 to twice the
    /// last; `None` with no history), for the device run's log (R571: a
    /// frame starts behind the scan only while this band fits a refresh).
    #[must_use]
    pub fn render_times(&self) -> Option<(u32, u32)> {
        self.sched.band()
    }

    /// Times one whole-screen 2D copy from the picture on screen into the
    /// one not shown (approval 2026-10-29 on its sheet,
    /// `docs/research/sheets/r20-startup-copy-timing.md`; audit C94), so the
    /// copy fallback has a time on this unit at this clock from the first
    /// frame. With nothing in flight the two pictures hold the same frame,
    /// so the copy changes nothing shown, and 2D's next frame redraws its
    /// changes over it as ever. Run by [`Self::frame`] while a scene is open
    /// and no copy's time is known; `false` if it couldn't run (work in
    /// flight, or a stall).
    pub fn time_copy<C: Clock>(&mut self, clock: &mut C) -> bool {
        if self.job != Job::None || self.two_d.landed().is_some() {
            return false;
        }
        // Into the picture not shown once scan-out has left it. Its last
        // frame's changes still owed (2D's catch-up) are the shown
        // picture's already: copied whole, it holds the frame on screen,
        // and the catch-up redraws the same changes.
        self.two_d.settle();
        let front = self.two_d.front();
        let [s0, s1] = self.two_d.screens();
        let back = if front == s0 { s1 } else { s0 };
        let all = [Rect::new(0, 0, 480, 640)];
        self.copy_screens(back, front, &all, clock)
    }

    /// A host replay's service (LegacySync, audit C112) given the X51v's
    /// measured times: its models take none, so its schedules would stay
    /// empty and every 3D render be held. Where a render starts changes
    /// only its timing, never its pixels.
    #[cfg(feature = "host")]
    pub fn host_times(&mut self, render: (u32, u32), copy_us: u32) {
        self.sched.record_bounds(render.0, render.1);
        self.copies.record(copy_us);
    }

    /// The clock changed (a rung of ADR-0035's ladder): render and copy
    /// times are the old clock's, so both are forgotten; the next frame
    /// with a scene open times a copy again.
    pub fn clock_changed(&mut self) {
        self.sched.reset();
        self.copies.reset();
    }

    /// The display's scan from its pixel clock (R111: each measured on the
    /// X51v), or `None` for a clock without a measured scan: no frame then
    /// starts behind the scan.
    fn scan(&mut self) -> Option<Scan> {
        match self.two_d.parts().0.regs.read32(dreg::DISPPLL) {
            pll::SIXTY => Some(scan::X51V_60HZ),
            pll::WM => Some(scan::X51V),
            _ => None,
        }
    }

    /// The scan line now. A 2D frame with no scene open, held in the
    /// picture at `at` (R115 part 2, approval 2026-10-30 on
    /// `docs/research/sheets/r115-no-flip-2d.md`): drawn into screen 1 with
    /// screen 0 shown, only its changed rectangles are copied into screen
    /// 0, at a line the copy stays behind the scan ([`Job::Copy2d`], the
    /// path 2D beside a scene takes: no wait for the blanking). With no
    /// window for the copy (no copy timed yet, or a change too large for
    /// its rows' time), or drawn into screen 0 while screen 1 is shown, it
    /// is flipped in the blanking instead ([`Job::Flip`]), after which
    /// screen 0 is shown and the frames after it go by the copy.
    fn two_d_alone<C: Clock>(&mut self, at: usize, drawn: &[Rect], clock: &mut C) -> Step {
        let mut rects = [Rect::default(); MAX_DIRTY];
        let k = two_d_rects(&mut rects, drawn);
        let px: u32 = rects[..k]
            .iter()
            .map(|r| u32::from(r.w) * u32::from(r.h))
            .sum();
        // A large change flips: its copy would take milliseconds of the
        // engine after a narrow window (emu-today, 2026-10-30: whole-screen
        // frames by the copy answered in up to 1.8 s); the flip costs
        // nothing once its blanking comes.
        // Into whichever picture is shown: after a flip that is screen 1,
        // and flipping back would make every frame after a flip flip too
        // (today-0015: 53 of ~54 frames flipped).
        let window = if px > COPY_MAX_PX {
            self.starts.flips_large += 1;
            None
        } else if self.fade_wants_flip() || self.two_d.depth_busy() {
            // The fade's frame: the old picture stays whole under the video
            // plane, so the new one is flipped, never copied into it. An
            // opening in depth's frames and its landing: the planes change
            // with the flip.
            None
        } else if at == self.two_d.front() {
            // Drawn into the picture shown (never, as the 2D renderer draws
            // into the other): nothing to copy from, so flipped as before.
            None
        } else {
            let w = self.copy_window(&rects[..k]);
            if w.is_none() {
                self.starts.flips_no_window += 1;
                self.starts.last_no_window_line = Some(self.scan_line());
            }
            w
        };
        if let Some((from, to)) = window {
            self.job = Job::Copy2d { from, to };
            return self.poll_job(clock);
        }
        self.job = Job::Flip {
            since: clock.now_us(),
            posted: None,
        };
        self.poll_job(clock)
    }

    /// `None` once the scan is in `from..=to`; if it gets there within
    /// [`FLIP_LEAD_US`], it waits for it on the CPU first (a few us at a
    /// time, at most about that long); else a wait until then. A caller
    /// waking a millisecond or two late still meets a narrow window
    /// (emu-today, 2026-10-30: copies waiting on a wake for a few lines'
    /// window missed refresh after refresh). The 3D core's start and an
    /// aside frame's copy too since today-0138: a start whose window had
    /// narrowed was missed ten refreshes running, 168 ms. A `to` past the
    /// refresh's last line is in the next one.
    fn reach_line<C: Clock>(&mut self, from: u32, to: u32, clock: &mut C) -> Option<Step> {
        let total = scan::X51V_60HZ.total;
        let ns = self.scan().unwrap_or(scan::X51V_60HZ).line_ns;
        let lead = FLIP_LEAD_US.saturating_mul(1000).div_ceil(ns);
        let t0 = clock.now_us();
        loop {
            let line = self.scan_line();
            if (from..=to).contains(&line) || (to >= total && line <= to - total) {
                return None;
            }
            let until = (from % total + total - line % total) % total;
            if until > lead || clock.now_us().wrapping_sub(t0) > 2 * FLIP_LEAD_US {
                let early = (from % total + total - lead.min(until)) % total;
                return Some(Step::Wait(self.when_line(early, clock)));
            }
            clock.delay_us(5);
        }
    }

    /// The held 2D frame (no scene) flipped once the scan is within
    /// [`FLIP_LEAD_US`] of the flip lines (the renderer's flip waits the
    /// rest, at most that), else a wait until then: the CPU doesn't wait a
    /// refresh for it (R115). A clock with no measured scan flips at once,
    /// as before.
    ///
    /// Better where the plane is alone (no layer, no fade, no opening in
    /// depth) and the renderer has a list's place: the flip posted at once,
    /// and the CPU asleep until the chip has made it (R610; no wait for the
    /// blanking to spin through, and a late wake no longer slips a
    /// refresh). The list lies off the die: no render is in flight here
    /// (one job at a time), as ADR-0034 asks.
    fn flip_2d<C: Clock>(&mut self, since: u32, posted: Option<u32>, clock: &mut C) -> Step {
        let now = clock.now_us();
        if let Some(at) = posted {
            if self.two_d.flip_posted() {
                if now.wrapping_sub(at) <= 2 * REFRESH_US {
                    return Step::Wait(self.when_line(POSTED_BY, clock));
                }
                // The CPU writes it: slept to its lines like any flip (on
                // any line, the write spun up to a refresh for them), but
                // for a scan that never gets there.
                if now.wrapping_sub(at) <= 4 * REFRESH_US
                    && let Some(wait) = self.reach_line(FLIP_LINES.0, FLIP_LINES.1, clock)
                {
                    return wait;
                }
                self.two_d.write_posted();
                self.starts.flips_refused += 1;
            } else {
                self.starts.flips_posted += 1;
            }
        } else if self.scan().is_some()
            && self.fade.is_none()
            && self.no_layer()
            && self.two_d.post_flip()
        {
            self.job = Job::Flip {
                since,
                posted: Some(now),
            };
            return Step::Wait(self.when_line(POSTED_BY, clock));
        } else if let Some(sc) = self.scan() {
            // An opening's first flip puts the video plane on: set up
            // unseen as soon as the scan allows, apart from the flip, which
            // is then like any other (set up just before it, a caller held
            // up between the two spun a whole refresh on the CPU).
            if !self.two_d.depth_place() {
                let from = *rp_mbx_render::PLACE_FROM.start();
                return Step::Wait(self.when_line(from, clock));
            }
            if let Some(wait) = self.reach_line(FLIP_LINES.0, FLIP_LINES.1, clock) {
                return wait;
            }
            // (put on again if the flip misses: it is the picture shown)
            self.fade_rise();
            if !self.two_d.try_flip() {
                // Held up since the look at the line: the next refresh's.
                let lead = FLIP_LEAD_US.saturating_mul(1000).div_ceil(sc.line_ns);
                let from = rp_drv_mbx_display::FLIP_FROM.saturating_sub(lead);
                return Step::Wait(self.when_line(from, clock));
            }
        } else {
            self.fade_rise();
            self.two_d.flip();
        }
        self.job = Job::None;
        self.fade_flipped(clock);
        self.starts.flips_waited += 1;
        if clock.now_us().wrapping_sub(since) > REFRESH_US {
            self.starts.flips_slipped += 1;
        }
        Step::Shown
    }

    fn scan_line(&mut self) -> u32 {
        self.two_d.parts().0.regs.read32(dreg::DVLNUM) & 0xFFF
    }

    /// When the scan reaches `line` (the next time), on the clock.
    fn when_line<C: Clock>(&mut self, line: u32, clock: &mut C) -> u32 {
        let total = scan::X51V_60HZ.total;
        let ns = self.scan().unwrap_or(scan::X51V_60HZ).line_ns;
        let lines = (line % total + total - self.scan_line() % total) % total;
        clock
            .now_us()
            .wrapping_add((u64::from(lines.max(1)) * u64::from(ns) / 1000) as u32)
    }

    /// How the open scene's next frame starts (R20), recomputed every
    /// frame: behind the scan where the schedule fits it; else into screen
    /// 1 (`aside_ok`: screen 1 holds the frame, and the fallback into it is
    /// allowed) when the copy of the area and of `held` (2D's changes held
    /// in screen 1) has a window; else held.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn plan_3d<C: Clock>(&mut self, aside_ok: bool, held: &[Rect], clock: &mut C) -> Option<Start> {
        let scan = self.scan();
        let own = if self.steady {
            self.own_band(clock)
        } else {
            None
        };
        let s = self.open()?;
        let band = (u32::from(s.y), u32::from(s.h));
        let area = Rect::new(s.x, s.y, s.w, s.h);
        let top_down = s.r.tile_order().top_down();
        let opaque = s.r.background().is_some() || self.compose_scene();
        self.planned_slow = 0;
        if self.steady && opaque && self.spike_guard == 0 && top_down {
            if let Some(times) = own.or_else(|| self.sched.band_steady())
                && let Some((from, to)) = scan.and_then(|sc| scan::window_for(&sc, times, band))
            {
                self.planned_slow = times.1;
                return Some(Start::Screen0 { from, to });
            }
        } else if let Some((from, to)) = scan.and_then(|sc| self.sched.window(&sc, top_down, band))
        {
            return Some(Start::Screen0 { from, to });
        }
        if aside_ok && self.screen1_3d {
            let mut rects = [Rect::default(); MAX_DIRTY + 1];
            let n = copy_rects(&mut rects, area, held);
            if let Some((from, to)) = self.copy_window(&rects[..n]) {
                return Some(Start::Screen1 { from, to });
            }
        }
        Some(Start::Hold)
    }

    /// The next frame's own band (R479, [`Schedule::band_of`]): its lists
    /// made for the screen shown, where it goes if a window fits (made
    /// again for the other, if none does), and their cost known from them.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    fn own_band<C: Clock>(&mut self, clock: &mut C) -> Option<(u32, u32)> {
        let safe = self.two_d.screens()[0];
        let s = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))?;
        Self::cures(s, false);
        let target = Self::target(s, safe);
        if !s.r.still_prepared(&target) {
            let (e, mem) = self.two_d.parts();
            if !s.r.prepare(&mut e.regs, mem, clock, target).ok()? {
                return None;
            }
        }
        self.sched.band_of(s.r.prepared_us()?)
    }

    /// K9: the open scene is the moving list's compose (R414), whose every
    /// tile holds the backdrop object: opaque as a scene with a background
    /// colour is (no tile shows what lies under the scene).
    fn compose_scene(&self) -> bool {
        let mine = self.three_d.as_deref().and_then(|t| t.compose.client);
        self.open()
            .is_some_and(|s| mine.is_some_and(|c| c.0 == s.owner))
    }

    /// The window a copy of `rects` (in order) may start in on the
    /// display's scan, from the copies' recent times (`None`: no copy
    /// timed yet, an unmeasured clock, or no window).
    fn copy_window(&mut self, rects: &[Rect]) -> Option<(u32, u32)> {
        let scan = self.scan()?;
        let band = self.copies.band()?;
        let mut spans = [(0, 0, 0); MAX_DIRTY + 1];
        for (sp, r) in spans.iter_mut().zip(rects) {
            *sp = (
                u32::from(r.y),
                u32::from(r.h),
                u32::from(r.w) * u32::from(r.h),
            );
        }
        scan::copy_window(&scan, band, &spans[..rects.len()])
    }

    /// The divide-1 cures for the next render: on into screen 1 when
    /// [`Self::sdram_cures`] is on, else off (the renderer is idle here:
    /// a frame's render starts only with none in flight).
    fn cures(s: &mut Scene, on: bool) {
        let _ = s.r.set_underlay(on);
        let _ = s.r.set_overlay(on);
    }

    /// The scene's target: its area of the picture at `at`.
    fn target(s: &Scene, at: usize) -> Target {
        Target {
            picture: Picture {
                at: at as u32,
                ..Picture::screen(0)
            },
            x: s.x,
            y: s.y,
        }
    }

    /// [`Mbx2dRenderer::copy_screens`], counted when it stalls; one of an
    /// eighth of the screen or more is timed into the copies' schedule.
    fn copy_screens<C: Clock>(
        &mut self,
        dst: usize,
        src: usize,
        rects: &[Rect],
        clock: &mut C,
    ) -> bool {
        let t0 = clock.now_us();
        if dst == self.two_d.front() && self.two_d.depth_busy() {
            self.starts.shown_mid_depth += 1;
        }
        #[cfg(test)]
        if let Some((n, hook)) = self.before_copy {
            self.before_copy = if n > 1 { Some((n - 1, hook)) } else { None };
            if n == 1 {
                hook(self.two_d);
            }
        }
        let ok = self.two_d.copy_screens(dst, src, rects);
        let us = clock.now_us().wrapping_sub(t0);
        let px: u32 = rects.iter().map(|r| u32::from(r.w) * u32::from(r.h)).sum();
        if !ok {
            self.copy_stalls += 1;
        } else if px >= TIMED_COPY_PX && us > 0 {
            let whole = u64::from(us) * u64::from(scan::SCREEN_PX) / u64::from(px);
            self.copies.record(u32::try_from(whole).unwrap_or(u32::MAX));
        }
        ok
    }

    /// The open scene, if any.
    fn open(&self) -> Option<&Scene> {
        self.three_d.as_deref()?.scene.as_ref().filter(|s| s.live)
    }

    /// The open scene's area (x, y, w, h), if one is open: the screen
    /// recorder names it (R554), its drawing not recorded yet.
    #[must_use]
    pub fn scene_area(&self) -> Option<(u16, u16, u16, u16)> {
        self.open().map(|s| (s.x, s.y, s.w, s.h))
    }

    /// The open scene, if any, to change.
    fn open_mut(&mut self) -> Option<&mut Scene> {
        self.three_d
            .as_deref_mut()?
            .scene
            .as_mut()
            .filter(|s| s.live)
    }

    /// The 2700G lent to a game (Game Mode, os-build.md O4c-7), with
    /// nothing queued ([`Self::busy`] false: the caller polls first): the
    /// display's registers kept to put back ([`Self::take_back`]), and the
    /// screen shown copied into `shown` if it has room
    /// ([`SHOWN_WORDS`]), so the way back shows it at once while the rest
    /// is made again (game-mode-b.md's return, step 4: the screen never
    /// goes dark).
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn lend(&mut self, shown: Option<&mut [u32]>) -> Lent {
        let display = rp_drv_mbx_display::handback::Kept::take(&mut self.two_d.parts().0.regs);
        let shown = shown.is_some_and(|w| self.two_d.shown_words(w));
        Lent { display, shown }
    }

    /// The 2700G back from a game: the screen kept stored again (before
    /// the planes point at it), the display's registers put back where the
    /// game changed them, and every copy this service and the renderer
    /// kept in the chip's memory forgotten (each made again when next
    /// needed; the clients' pictures stale until composed into again, the
    /// wallpaper the caller's to store again). A scene left open is
    /// closed. Returns the display registers written.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn take_back(&mut self, lent: &Lent, shown: Option<&[u32]>) -> u32 {
        if lent.shown
            && let Some(w) = shown
        {
            self.two_d.store_shown(w);
        }
        let _ = self.two_d.parts().1.release();
        let n = lent.display.restore(&mut self.two_d.parts().0.regs);
        self.two_d.memory_lost();
        self.layer.memory_lost();
        self.compose_lost();
        if let Some(s) = self.three_d.as_deref_mut().and_then(|t| t.scene.as_mut())
            && s.live
        {
            let _ = s.r.release_in_place(&mut self.pool);
            s.live = false;
        }
        self.job = Job::None;
        (self.steady, self.carry_due, self.spike_guard) = (false, false, 0);
        self.kept_owner = None;
        self.seed = false;
        (self.fade, self.fly) = (None, None);
        self.epoch = self.epoch.wrapping_add(1);
        n
    }

    /// Moves on each time the 2700G's memory comes back from a game
    /// ([`Self::take_back`]): what a client holds there (its textures,
    /// pictures) is still its own but no longer holds what it put there. A
    /// client keeps the value it last saw and makes its things again when
    /// it moves (the carousel's faces read whatever the game left: the run,
    /// 2026-12-05).
    #[must_use]
    pub const fn memory_epoch(&self) -> u32 {
        self.epoch
    }

    /// The 2D renderer (wallpaper, showing the picture: the service's own
    /// set-up).
    pub fn two_d(&mut self) -> &mut Mbx2dRenderer<R, M> {
        self.tell_memory();
        self.two_d
    }

    /// What is at the 2700G's memory beside the CPU now, for the writes'
    /// times in the run log (R1199).
    pub(crate) fn tell_memory(&mut self) {
        self.tell_memory_as(self.job != Job::None);
    }

    /// [`Self::tell_memory`] with whether a frame is on its way.
    fn tell_memory_as(&mut self, frame: bool) {
        let second = !self.no_layer() || self.fade.is_some() || self.two_d.depth_busy();
        self.two_d.parts().1.working(frame, second);
    }

    /// A new client allowed `quota` bytes of 2700G memory.
    pub fn client(&mut self, quota: u32) -> Option<ClientId> {
        let i = self.clients.iter().position(|c| !c.live)?;
        self.clients[i] = ClientRec {
            live: true,
            quota,
            used: 0,
        };
        Some(ClientId(i as u8))
    }

    fn rec(&self, c: ClientId) -> Result<ClientRec, Error> {
        self.clients
            .get(usize::from(c.0))
            .copied()
            .filter(|r| r.live)
            .ok_or(Error::NoClient)
    }

    /// The pool's free bytes and its largest free block: the run log's
    /// line when a moving list is refused for room (R559).
    #[must_use]
    pub fn pool_room(&self) -> (u32, u32) {
        (self.pool.free_bytes(), self.pool.largest())
    }

    /// Bytes of 2700G memory the client holds.
    pub fn used(&self, c: ClientId) -> u32 {
        self.rec(c).map_or(0, |r| r.used)
    }

    /// Ends a client (with nothing in flight): its blocks go back to the
    /// pool, its scene closes.
    pub fn close(&mut self, c: ClientId) -> Result<(), Error> {
        self.rec(c)?;
        if self.open().is_some_and(|s| s.owner == c.0) {
            self.close_scene(c)?;
        }
        if self.job != Job::None {
            return Err(Error::Busy);
        }
        self.free_pictures(c)?;
        if self.kept_owner == Some(c.0) {
            self.kept_owner = None;
        }
        for k in 0..BLOCKS {
            if self
                .three_d
                .as_deref()
                .is_some_and(|t| t.blocks[k].tex.is_some() && t.blocks[k].owner == c.0)
            {
                self.drop_block(k);
            }
        }
        self.clients[usize::from(c.0)] = ClientRec::default();
        Ok(())
    }

    fn drop_block(&mut self, k: usize) {
        let Some(three_d) = self.three_d.as_deref_mut() else {
            return;
        };
        let b = &mut three_d.blocks[k];
        if let Some(t) = b.tex.take() {
            let n = if b.held != 0 { b.held } else { t.bytes() };
            b.held = 0;
            // A false here is the service's own bookkeeping gone wrong (a
            // block freed twice), never a run-time condition.
            let freed = self.pool.free(t.at, n);
            debug_assert!(freed, "texture block not in the pool");
            let owner = usize::from(b.owner);
            self.clients[owner].used = self.clients[owner].used.saturating_sub(n);
            b.generation = b.generation.wrapping_add(1);
        }
    }

    /// Uploads a texture of 16-bit texels for client `c` (see
    /// `rp_mbx3d_render::upload`), within its quota.
    pub fn upload_texture(
        &mut self,
        c: ClientId,
        code: u8,
        format: u32,
        texels: &[u16],
    ) -> Result<Handle, Error> {
        self.upload_with(c, code, format, 1, |pool, mem| {
            r3d::upload(pool, mem, code, format, texels)
        })
    }

    /// [`Self::upload_texture`] with each texel asked for by its place
    /// (`rp_mbx3d_render::upload_from`): no array of the texels first.
    pub fn upload_texture_from(
        &mut self,
        c: ClientId,
        code: u8,
        format: u32,
        texel: &dyn Fn(u32, u32) -> u16,
    ) -> Result<Handle, Error> {
        self.upload_with(c, code, format, 1, |pool, mem| {
            r3d::upload_from(pool, mem, code, format, texel)
        })
    }

    /// Uploads a texture of 16-bit texels with its mip levels made on the
    /// CPU (see `rp_mbx3d_render::upload_mipmapped`) for client `c`: a
    /// third more against its quota.
    pub fn upload_mipmapped(
        &mut self,
        c: ClientId,
        code: u8,
        format: u32,
        texels: &[u16],
    ) -> Result<Handle, Error> {
        self.upload_with(c, code, format, code.min(7) + 4, |pool, mem| {
            r3d::upload_mipmapped(pool, mem, code, format, texels)
        })
    }

    /// Uploads a texture of 32-bit texels (`0xAARRGGBB`) for client `c`.
    pub fn upload_texture32(
        &mut self,
        c: ClientId,
        code: u8,
        texels: &[u32],
    ) -> Result<Handle, Error> {
        self.upload_with(c, code, r3d::format::ARGB8888, 1, |pool, mem| {
            r3d::upload32(pool, mem, code, texels)
        })
    }

    /// Uploads a PVRTC texture compressed on the PC (see
    /// `rp_mbx3d_render::upload_pvrtc`) for client `c`: 4 or 2 bits a
    /// texel against its quota.
    pub fn upload_pvrtc(
        &mut self,
        c: ClientId,
        code: u8,
        format: u32,
        blocks: &[u32],
    ) -> Result<Handle, Error> {
        self.upload_with(c, code, format, 1, |pool, mem| {
            r3d::upload_pvrtc(pool, mem, code, format, blocks)
        })
    }

    /// A texture uploaded by `up` for client `c`, checked against its
    /// quota first (by the format's size).
    fn upload_with(
        &mut self,
        c: ClientId,
        code: u8,
        format: u32,
        levels: u8,
        up: impl FnOnce(&mut Pool, &mut M) -> Option<Texture>,
    ) -> Result<Handle, Error> {
        let rec = self.rec(c)?;
        let bytes = Texture {
            at: 0,
            code: code.min(7),
            format: format as u8,
            u_mode: 0,
            v_mode: 0,
            linear: false,
            levels,
            alpha32: false,
            rows: false,
            taller: 0,
        }
        .bytes();
        let three_d = self.three_d.as_deref_mut().ok_or(Error::No3d)?;
        if rec.used.saturating_add(bytes) > rec.quota {
            return Err(Error::Quota);
        }
        let k = three_d
            .blocks
            .iter()
            .position(|b| b.tex.is_none())
            .ok_or(Error::NoMemory)?;
        let (_, mem) = self.two_d.parts();
        let t = up(&mut self.pool, mem).ok_or(Error::NoMemory)?;
        let b = &mut three_d.blocks[k];
        b.owner = c.0;
        b.tex = Some(t);
        b.held = 0;
        self.clients[usize::from(c.0)].used += t.bytes();
        Ok(Handle {
            slot: k as u16,
            generation: b.generation,
        })
    }

    /// Client `c`'s texture behind `h`.
    fn texture(&self, c: ClientId, h: Handle) -> Result<Texture, Error> {
        let b = self
            .three_d
            .as_deref()
            .ok_or(Error::No3d)?
            .blocks
            .get(usize::from(h.slot))
            .ok_or(Error::BadHandle)?;
        match b.tex {
            Some(t) if b.owner == c.0 && b.generation == h.generation => Ok(t),
            _ => Err(Error::BadHandle),
        }
    }

    /// Gives a texture back (with nothing in flight). The caller empties
    /// the quads using it first.
    pub fn free(&mut self, c: ClientId, h: Handle) -> Result<(), Error> {
        self.rec(c)?;
        self.texture(c, h)?;
        if self.job != Job::None {
            return Err(Error::Busy);
        }
        self.drop_block(usize::from(h.slot));
        Ok(())
    }

    /// A picture block for client `c` read in place as a row texture (R491,
    /// SPB-3d: a carousel face): RGB565, `rows` rows held at a stride of
    /// `8 << code` texels, declared `2^taller` times taller than wide (the
    /// rows past `rows` never read: clamped), bilinear. Nothing is
    /// uploaded: [`Self::copy_rows_into`] or [`Self::halve_into`] fill it.
    pub fn picture_texture(
        &mut self,
        c: ClientId,
        code: u8,
        taller: u8,
        rows: u16,
    ) -> Result<Handle, Error> {
        let rec = self.rec(c)?;
        let t = r3d::Texture::rows_at(0, code.min(7), taller.min(1), r3d::format::RGB565);
        let held = (t.side() * 2 * u32::from(rows)).min(t.bytes());
        let three_d = self.three_d.as_deref_mut().ok_or(Error::No3d)?;
        if rec.used.saturating_add(held) > rec.quota {
            return Err(Error::Quota);
        }
        let k = three_d
            .blocks
            .iter()
            .position(|b| b.tex.is_none())
            .ok_or(Error::NoMemory)?;
        let at = self.pool.alloc(held, 128).ok_or(Error::NoMemory)?;
        let b = &mut three_d.blocks[k];
        b.owner = c.0;
        b.tex = Some(r3d::Texture { at, ..t }.with_linear(true));
        b.held = held;
        self.clients[usize::from(c.0)].used += held;
        Ok(Handle {
            slot: k as u16,
            generation: b.generation,
        })
    }

    /// Copies `rows` rows of `from` (whole width) from row `y0` into client
    /// `c`'s picture `h` ([`Self::picture_texture`]) from its first row, on
    /// the 2D engine (one copy, waited for). Refused while the 3D core is
    /// busy, or from the kept screen when it holds nothing usable.
    pub fn copy_rows_into(
        &mut self,
        c: ClientId,
        h: Handle,
        from: Shot,
        y0: u16,
        rows: u16,
    ) -> Result<(), Error> {
        let t = self.texture(c, h)?;
        if self.job != Job::None {
            return Err(Error::Busy);
        }
        let src = match from {
            Shot::Shown => self.two_d.front(),
            Shot::Kept if self.two_d.kept_ok() => self.two_d.kept_at(),
            Shot::Kept => return Err(Error::BadHandle),
        };
        let stride = t.side() * 2;
        let rows = rows.min((self.held(h) / stride) as u16);
        if self
            .two_d
            .copy_rows_out(t.at as usize, stride, src, y0, rows)
        {
            Ok(())
        } else {
            Err(Error::Busy)
        }
    }

    /// [`Self::copy_rows_into`] from the shown screen, handed to the engine
    /// and not waited for: the screen as it is now, kept for later
    /// ([`Self::halve_into`] waits for it). An app's picture was copied and
    /// halved as it was left, 27 ms of waiting in the first frame of every
    /// opening and closing (today-0136).
    pub fn keep_rows(&mut self, c: ClientId, h: Handle, y0: u16, rows: u16) -> Result<(), Error> {
        let t = self.texture(c, h)?;
        if self.job != Job::None {
            return Err(Error::Busy);
        }
        let src = self.two_d.front();
        let stride = t.side() * 2;
        let rows = rows.min((self.held(h) / stride) as u16);
        if self
            .two_d
            .send_rows_out(t.at as usize, stride, src, y0, rows)
        {
            Ok(())
        } else {
            Err(Error::Busy)
        }
    }

    /// Client `c`'s texture `h` ([`Self::picture_texture`], a carousel
    /// face) read into `out` from byte `offset` on (`Words::Read`), or
    /// written from it (`Words::Write`): the face kept on the card and
    /// brought back (R504). Owner and bounds checked as
    /// [`Self::write_picture`]: refused past the bytes the block holds, or
    /// while the 3D core is busy (it may be writing the block).
    pub fn texture_words(
        &mut self,
        c: ClientId,
        h: Handle,
        offset: u32,
        words: Words<'_>,
    ) -> Result<(), Error> {
        let t = self.texture(c, h)?;
        if self.job != Job::None {
            return Err(Error::Busy);
        }
        let n = match &words {
            Words::Read(o) => o.len(),
            Words::Write(i) => i.len(),
        };
        let end = u64::from(offset) + 4 * n as u64;
        if !offset.is_multiple_of(4) || end > u64::from(self.held(h)) {
            return Err(Error::BadWindow);
        }
        let at = (t.at + offset) as usize;
        self.tell_memory();
        let (_, mem) = self.two_d.parts();
        match words {
            Words::Read(out) => {
                for (k, w) in out.iter_mut().enumerate() {
                    *w = mem.load(at + 4 * k).ok_or(Error::BadWindow)?;
                }
            }
            Words::Write(words) => {
                mem.store(at, words);
                mem.sync();
            }
        }
        Ok(())
    }

    /// Bytes block `h` holds.
    fn held(&self, h: Handle) -> u32 {
        self.three_d
            .as_deref()
            .and_then(|t| t.blocks.get(usize::from(h.slot)))
            .and_then(|b| b.tex.map(|t| if b.held != 0 { b.held } else { t.bytes() }))
            .unwrap_or(0)
    }

    /// Client `c`'s picture `from`'s top-left `w` x `h` pixels drawn 1:1
    /// into its picture `to` at half the size, each 2 x 2 block averaged by
    /// the 3D core's write-out (`0x644`, runs T2 and T3: measured free on
    /// the X51v): a carousel face's half picture (SPB-3d), no CPU work.
    /// `w` x `h` whole 8 x 16 tiles; `to` must hold `to_row + h / 2` rows, written from its row `to_row` (a face made in bands). Runs to
    /// the end (one render, ~15 ms for a page); refused while a scene is
    /// open or the core is busy.
    pub fn halve_into<C: Clock>(
        &mut self,
        c: ClientId,
        from: Handle,
        to: Handle,
        (w, h): (u16, u16),
        to_row: u16,
        clock: &mut C,
    ) -> Result<(), Error> {
        let (src, dst) = (self.texture(c, from)?, self.texture(c, to)?);
        let stride = dst.side() * 2;
        if self.held(to) < stride * (u32::from(to_row) + u32::from(h / 2))
            || u32::from(w / 2) > dst.side()
        {
            return Err(Error::BadHandle);
        }
        self.picture_scene(c, (w, h))?;
        let u1 = (i64::from(r3d::UV_ONE) * i64::from(w) / i64::from(src.side())) as i32;
        let v1 = (i64::from(r3d::UV_ONE) * i64::from(h) / i64::from(src.height())) as i32;
        let draw = Draw::rect(
            0,
            0,
            i32::from(w),
            i32::from(h),
            Paint::Texture {
                tex: src.with_linear(false),
                uv: [(0, 0), (u1, 0), (u1, v1), (0, v1)],
                tint: 0xFFFF_FFFF,
            },
        );
        let target = Target {
            picture: Picture {
                at: dst.at + stride * u32::from(to_row),
                stride,
                w,
                h,
                format: r3d::PixelFormat::Rgb565,
            },
            x: 0,
            y: 0,
        };
        let res = self
            .set_one(&draw)
            .and_then(|()| self.render_picture(target, true, clock));
        self.picture_done();
        res
    }

    /// The scene [`Self::halve_into`] and [`Self::draw_into`] draw in, open
    /// for client `c` over `w` x `h`: refused while another is or the core
    /// is busy.
    fn picture_scene(&mut self, c: ClientId, (w, h): (u16, u16)) -> Result<(), Error> {
        if self.job == Job::None {
            self.compose_yield();
        }
        if self.open().is_some() || self.job != Job::None {
            return Err(Error::Busy);
        }
        if self.layer().is_some() || self.layer_due() {
            return Err(Error::LayerAnd3d);
        }
        // (a picture read may be a copy only handed in: [`Self::keep_rows`])
        if !self.two_d.finish() {
            return Err(Error::Busy);
        }
        let params = if self.lists_on_die {
            rp_vram_map::LISTS_ON_DIE
        } else {
            rp_vram_map::PARAMS
        };
        if !self.three_d.as_deref().is_some_and(|t| t.scene.is_some()) {
            self.scene_room()?;
        }
        self.reopen(c, Rect::new(0, 0, w, h), params)
    }

    /// `draw` alone in the open scene.
    fn set_one(&mut self, draw: &Draw) -> Result<(), Error> {
        let s = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut())
            .ok_or(Error::No3d)?;
        let (_, mem) = self.two_d.parts();
        s.r.set(mem, 0, Some(draw)).map_err(Error::Scene)
    }

    /// The open scene rendered into `target`, at half the size if `halve`,
    /// and waited for.
    fn render_picture<C: Clock>(
        &mut self,
        target: Target,
        halve: bool,
        clock: &mut C,
    ) -> Result<(), Error> {
        let Some(s) = self.three_d.as_deref_mut().and_then(|t| t.scene.as_mut()) else {
            return Err(Error::No3d);
        };
        let (e, mem) = self.two_d.parts();
        s.r.set_halve(halve);
        let res = match s.r.render(&mut e.regs, mem, clock, target) {
            Ok(_) => {
                let t0 = clock.now_us();
                loop {
                    match s.r.poll(&mut e.regs, mem, clock) {
                        r3d::Poll::Done(_) | r3d::Poll::Idle => break Ok(()),
                        r3d::Poll::Wait(at) if clock.now_us().wrapping_sub(t0) < 200_000 => {
                            let now = clock.now_us();
                            clock.delay_us(at.wrapping_sub(now).clamp(1, 2_000));
                        }
                        _ => break Err(Error::Busy),
                    }
                }
            }
            Err(e) => Err(Error::Scene(e)),
        };
        s.r.set_halve(false);
        res
    }

    /// [`Self::picture_scene`]'s scene let go.
    fn picture_done(&mut self) {
        if let Some(s) = self.three_d.as_deref_mut().and_then(|t| t.scene.as_mut()) {
            let freed = s.r.release_in_place(&mut self.pool);
            debug_assert!(freed, "the scene's regions not in the pool");
            s.live = false;
        }
        self.after_3d();
    }

    /// `quads` over `back` drawn by the 3D core into client `c`'s picture
    /// `to`, its top-left `w` x `h` pixels (whole 8 x 16 tiles), and waited
    /// for: what lies under a card about to fly off (R1197). Refused as
    /// [`Self::halve_into`] is.
    pub fn draw_into<C: Clock>(
        &mut self,
        c: ClientId,
        to: Handle,
        (w, h): (u16, u16),
        back: u32,
        quads: &mut dyn Iterator<Item = Quad>,
        clock: &mut C,
    ) -> Result<(), Error> {
        let dst = self.texture(c, to)?;
        let stride = dst.side() * 2;
        if self.held(to) < stride * u32::from(h) || u32::from(w) > dst.side() {
            return Err(Error::BadHandle);
        }
        self.picture_scene(c, (w, h))?;
        let target = Target {
            picture: Picture {
                at: dst.at,
                stride,
                w,
                h,
                format: r3d::PixelFormat::Rgb565,
            },
            x: 0,
            y: 0,
        };
        let res = self
            .set_background(c, Some(back))
            .and_then(|()| {
                quads
                    .enumerate()
                    .try_for_each(|(k, q)| self.set(c, k, Some(&q)))
            })
            .and_then(|()| self.render_picture(target, false, clock));
        self.picture_done();
        res
    }

    /// Opens the 3D scene for client `c`: the area `w` x `h` at `(x, y)`
    /// (whole 8 x 16 tiles) belongs to 3D from now on (G1, option A):
    /// whatever 2D draws there is drawn over by the scene before each
    /// flip.
    pub fn open_scene(&mut self, c: ClientId, x: u16, y: u16, w: u16, h: u16) -> Result<(), Error> {
        self.rec(c)?;
        if self.three_d.is_none() {
            return Err(Error::No3d);
        }
        // A scene's frames copy into the shown screen: no fade under it.
        if self.job == Job::None && !self.planes_alone() {
            self.job = Job::Clear;
            return Err(Error::Busy);
        }
        self.fade_frame(false);
        if self.job == Job::None {
            self.compose_yield();
        }
        if self.open().is_some() || self.job != Job::None {
            return Err(Error::Busy);
        }
        if self.layer().is_some() || self.layer_due() {
            return Err(Error::LayerAnd3d);
        }
        let pic = Picture::screen(0);
        if u32::from(x) + u32::from(w) > u32::from(pic.w)
            || u32::from(y) + u32::from(h) > u32::from(pic.h)
        {
            return Err(Error::Scene(r3d::Error::BadTarget));
        }
        let params = if self.lists_on_die {
            rp_vram_map::LISTS_ON_DIE
        } else {
            rp_vram_map::PARAMS
        };
        if !self.three_d.as_deref().is_some_and(|t| t.scene.is_some()) {
            self.scene_room()?;
        }
        self.reopen(c, Rect::new(x, y, w, h), params)
    }

    /// The scene's room made (once: one renderer, ~6 KiB, built on this
    /// frame's stack and moved in), closed; every scene after reuses it
    /// ([`Self::reopen`]). Called where the stack is shallow: at
    /// [`Self::lend_rows`], or the first [`Self::open_scene`].
    #[inline(never)]
    fn scene_room(&mut self) -> Result<(), Error> {
        let t = self.three_d.as_deref_mut().ok_or(Error::No3d)?;
        // Built straight into its place, one expression: an `ok_or` on the
        // renderer, or the scene made first and inserted after, each copied
        // its ~6 KiB through the stack once more (os-slim F12: a 17 KB
        // frame in the Thumb build, 85% of rp-today's stack).
        let s = t.scene.insert(Scene {
            owner: 0,
            r: match r3d::Renderer::new_in(
                &mut self.pool,
                8,
                16,
                rp_vram_map::PARAMS,
                rp_vram_map::PM_TABLE,
            ) {
                Some(r) => r,
                None => return Err(Error::NoMemory),
            },
            x: 0,
            y: 0,
            w: 8,
            h: 16,
            resets: 0,
            live: false,
        });
        let freed = s.r.release_in_place(&mut self.pool);
        debug_assert!(freed, "the scene's regions not in the pool");
        Ok(())
    }

    /// Opens client `c`'s scene over `area` in the kept room (its renderer
    /// made again in place), its lists in `params`. The caller has checked
    /// that none is open and nothing is in flight.
    fn reopen(
        &mut self,
        c: ClientId,
        area: Rect,
        params: rp_vram_map::Region,
    ) -> Result<(), Error> {
        self.core_free()?;
        let spill = self.lists_on_die;
        let Some(s) = self.three_d.as_deref_mut().and_then(|t| t.scene.as_mut()) else {
            return Err(Error::No3d);
        };
        if !s.r.reset(
            &mut self.pool,
            (area.w, area.h),
            params,
            rp_vram_map::PM_TABLE,
        ) {
            return Err(Error::NoMemory);
        }
        (s.owner, s.x, s.y, s.w, s.h) = (c.0, area.x, area.y, area.w, area.h);
        (s.resets, s.live) = (0, true);
        if spill {
            // A frame whose lists outgrow the on die moves them to SDRAM
            // once, counted (`list_spills`).
            if let Err(e) = s.r.set_spill(Some(rp_vram_map::PARAMS)) {
                let _ = s.r.release_in_place(&mut self.pool);
                s.live = false;
                return Err(Error::Scene(e));
            }
        }
        Ok(())
    }

    /// Closes client `c`'s scene (with nothing in flight); its area goes
    /// back to 2D, redrawn whole on the next frame.
    pub fn close_scene(&mut self, c: ClientId) -> Result<(), Error> {
        if !self.open().is_some_and(|s| s.owner == c.0) {
            return Err(Error::NotYourScene);
        }
        if self.job != Job::None {
            return Err(Error::Busy);
        }
        if let Some(s) = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))
        {
            let freed = s.r.release_in_place(&mut self.pool);
            debug_assert!(freed, "the scene's regions not in the pool");
            s.live = false;
        }
        (self.steady, self.carry_due, self.spike_guard) = (false, false, 0);
        self.two_d.invalidate_all();
        Ok(())
    }

    fn scene(&mut self, c: ClientId) -> Result<&mut Scene, Error> {
        match self.open_mut() {
            Some(s) if s.owner == c.0 => Ok(s),
            _ => Err(Error::NotYourScene),
        }
    }

    /// Client `c`'s scene background (see `Renderer::set_background`).
    pub fn set_background(&mut self, c: ClientId, argb: Option<u32>) -> Result<(), Error> {
        self.scene(c)?.r.set_background(argb).map_err(Error::Scene)
    }

    /// The order client `c`'s scene lists its tiles in (with nothing in
    /// flight): a top-down one (the default, rows) the scan can lead; any
    /// other (the checkerboard) never starts behind the scan, so it goes by
    /// the copy fallback (R20; R110's device run drives both).
    pub fn set_tile_order(&mut self, c: ClientId, order: r3d::TileOrder) -> Result<(), Error> {
        let busy = self.job != Job::None;
        let s = self.scene(c)?;
        if busy {
            return Err(Error::Busy);
        }
        s.r.set_tile_order(order);
        Ok(())
    }

    /// Puts `q` in slot `slot` of client `c`'s scene (or empties it); its
    /// texture must be one of `c`'s. Positions are the area's.
    pub fn set(&mut self, c: ClientId, slot: usize, q: Option<&Quad>) -> Result<(), Error> {
        let draw = match q {
            None => None,
            Some(q) => {
                let paint = match q.fill {
                    Fill::Flat(c) => Paint::Flat(c),
                    Fill::Gouraud(cs) => Paint::Gouraud(cs),
                    Fill::Texture {
                        tex,
                        uv,
                        tint,
                        u_mode,
                        v_mode,
                        linear,
                    } => Paint::Texture {
                        tex: self
                            .texture(c, tex)?
                            .with_modes(u_mode, v_mode)
                            .with_linear(linear),
                        uv,
                        tint,
                    },
                    Fill::Projected {
                        tex,
                        uv,
                        tints,
                        rhw,
                    } => Paint::Projected {
                        // Seen in perspective: always filtered.
                        tex: self.texture(c, tex)?.with_linear(true),
                        uv,
                        tints,
                        rhw,
                    },
                };
                Some(Draw {
                    corners: q.corners,
                    paint,
                    blend: q.blend,
                    depth: q.depth,
                    alpha: q.alpha,
                })
            }
        };
        if self.job != Job::None && !self.beside {
            return Err(Error::Busy);
        }
        let s = match self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))
        {
            Some(s) if s.owner == c.0 => s,
            _ => return Err(Error::NotYourScene),
        };
        let (_, mem) = self.two_d.parts();
        s.r.set(mem, slot, draw.as_ref()).map_err(Error::Scene)
    }

    /// Keeps client `c`'s screen as shown now for a return to it (the
    /// ruling of 2026-11-12 on R191: Today's last picture): the next
    /// frame drawn copies it into the kept picture (one engine copy,
    /// `Mbx2dRenderer::keep_shown`). Call as the screen is left, before
    /// anything else is drawn. Replaces any client's kept screen.
    pub fn keep_screen(&mut self, c: ClientId) -> Result<(), Error> {
        self.rec(c)?;
        self.kept_owner = Some(c.0);
        self.two_d.keep_shown();
        Ok(())
    }

    /// The number of the whole screen the kept picture holds; `None` while it
    /// holds none that is usable. Another number once any other was kept or
    /// composed there: what is taken from it in a later pass (a ring face)
    /// is taken only while the number holds.
    #[must_use]
    pub fn kept_number(&self) -> Option<u32> {
        self.two_d.kept_number()
    }

    /// The next [`Self::frame`] or [`Self::frame_commit`] of client `c`
    /// starts from its kept screen ([`Self::keep_screen`]) and draws only
    /// the frame's damage over it: the caller marks only where its list
    /// differs from the kept screen's (`rp_draw::changes`). Refused
    /// (`BadHandle`: another client's or none; `Busy`: not usable, the
    /// wallpaper changed or its copy didn't land whole) when it can't:
    /// the caller then marks the whole screen. One frame only: the next
    /// call takes it whether it draws or not.
    pub fn seed_next_frame(&mut self, c: ClientId) -> Result<(), Error> {
        self.rec(c)?;
        if self.kept_owner != Some(c.0) {
            return Err(Error::BadHandle);
        }
        if !self.two_d.kept_ok() {
            return Err(Error::Busy);
        }
        self.seed = true;
        Ok(())
    }

    /// How often the open scene's renderer has set the 3D core up (each
    /// stops everything for milliseconds).
    #[must_use]
    pub fn core_set_ups(&self) -> u32 {
        self.three_d
            .as_deref()
            .and_then(|t| t.scene.as_ref())
            .map_or(0, |s| s.r.core_resets())
    }

    /// Starts a frame: the 2D `frame`, then the 3D area over it in the
    /// same picture, then the flip ([`Self::poll`] drives it). A frame with
    /// no 2D change still shows the scene's changes.
    pub fn frame<C: Clock>(&mut self, frame: &Frame, clock: &mut C) -> Result<Step, Error> {
        let seed = core::mem::take(&mut self.seed);
        if self.job != Job::None || self.aside_held() {
            return Err(Error::Busy);
        }
        // The look's fade draws its one frame under the old picture; any
        // later frame ends it first (it would draw into that picture), and
        // so does any but its own frames an opening in depth: on the flip
        // lines, slept to, the caller's frame then asked for again.
        if !self.make_way(frame, clock) {
            self.seed = seed;
            return Err(Error::Busy);
        }
        self.fade_frame(true);
        // A carry put off, and the scene has no frame of its own coming:
        // screen 1 level before 2D draws into it.
        if self.carry_due && !self.open().is_some_and(|s| s.r.dirty() != 0) {
            self.settle_carry(clock);
        }
        // No copy's time known (the service just started, or the clock
        // changed): one copy timed first, so no frame waits for one (audit
        // C94); 2D frames with no scene go by the copy too (R115 part 2).
        if self.copies.band().is_none() {
            self.time_copy(clock);
        }
        // Unusable since it was asked for: drawn whole (the frame's damage
        // assumed the kept screen under it).
        if seed && !self.two_d.seed() {
            self.two_d.invalidate_all();
        }
        // An app opening in depth needs the video plane: free unless the
        // page layer, a scene or the look's fade has it (then its frames
        // land at once).
        let free = self.no_layer() && self.open().is_none() && self.fade.is_none();
        self.two_d.allow_depth(free);
        let t0 = self.row_ticks()();
        self.tell_memory_as(true);
        self.two_d.draw(frame);
        self.part_took(7, t0);
        // A commit held by a drop (E6): this frame is its 2D part, its
        // layer flipped with it (no scene: one waits for the layer).
        let held = self.open().is_none() && self.take_held();
        if self.two_d.landed().is_some() || !self.two_d.poll() {
            if held {
                self.job = Job::Commit { aside: false };
                return Ok(self.poll(clock));
            }
            self.job = Job::TwoD;
            return Ok(self.poll_job(clock));
        }
        if held {
            // Nothing drawn: the layer alone, at the plane window.
            return Ok(self.poll(clock));
        }
        // No 2D change. Nothing changed in the scene either: nothing to do
        // (and nothing for a fade to show: it ends).
        if self.open().is_none_or(|s| s.r.dirty() == 0) {
            self.fade_end();
            return Ok(Step::Idle);
        }
        // The 3D core draws only with screen 0 on screen (C71 ruling R-B).
        // If screen 1 is, both hold the same frame (`back`): screen 0 is
        // shown first, a whole frame.
        let [safe, other] = self.two_d.screens();
        let flipped = self.two_d.front() != safe;
        if flipped {
            if self.two_d.back() != Some(safe) {
                return Ok(Step::Idle); // screen 0 not caught up yet
            }
            self.two_d.flip_back();
            self.two_d.settle();
        }
        // R489: a 3D frame drawn into screen 0, the screen shown.
        if self.two_d.depth_busy() {
            self.starts.shown_mid_depth += 1;
        }
        // Screen 1 holds the same frame as screen 0 (the fallback may draw
        // it).
        let same = self.two_d.back() == Some(other);
        let step = match self.plan_3d(same, &[], clock) {
            Some(Start::Screen1 { from, to }) => self.aside(other, false, (from, to), clock),
            Some(Start::Hold) => {
                // The scene stays dirty: a later frame renders it.
                self.starts.held += 1;
                Step::Idle
            }
            Some(start) => self.arm(start, clock),
            None => Step::Idle,
        };
        Ok(match step {
            Step::Idle if flipped => Step::Shown,
            s => s,
        })
    }

    /// Readies the scene's frame to start on screen 0 (on screen) at its
    /// window's line ([`Job::Armed`]), its lists written now where the core
    /// allows (so the start is only the start); `Idle` if nothing changed.
    fn arm<C: Clock>(&mut self, start: Start, clock: &mut C) -> Step {
        let Start::Screen0 { from, to } = start else {
            return Step::Idle;
        };
        let safe = self.two_d.screens()[0];
        let t0 = self.row_ticks()();
        let Some(s) = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))
        else {
            return Step::Idle;
        };
        Self::cures(s, false);
        let target = Self::target(s, safe);
        let (e, mem) = self.two_d.parts();
        // (R824: made while the last frame rendered)
        let made = if s.r.still_prepared(&target) {
            Ok(true)
        } else {
            s.r.prepare(&mut e.regs, mem, clock, target)
        };
        let prepared = match made {
            Ok(true) => true,
            Ok(false) => return Step::Idle,
            // The core needs setting up: written at the start instead.
            Err(r3d::Error::Busy) => false,
            Err(_) => return Step::Idle,
        };
        self.job = Job::Armed { from, to, prepared };
        self.part_took(8, t0);
        self.poll_job(clock)
    }

    /// Starts the scene's frame into screen 1 at `other` while screen 0 is
    /// shown (R20's fallback), its copy into screen 0 to start at a line in
    /// `from..=to`: `held`, 2D's frame is held there.
    fn aside<C: Clock>(
        &mut self,
        other: usize,
        held: bool,
        (from, to): (u32, u32),
        clock: &mut C,
    ) -> Step {
        let on = self.screen1_cures();
        let stale = core::mem::take(&mut self.carry_due);
        let Some(s) = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))
        else {
            return Step::Idle;
        };
        if stale {
            // Screen 1's area is behind (a carry put off): drawn whole.
            s.r.invalidate_all();
        }
        Self::cures(s, on);
        let target = Self::target(s, other);
        let (e, mem) = self.two_d.parts();
        let t0 = clock.now_us();
        let res = s.r.render(&mut e.regs, mem, clock, target);
        self.after_3d();
        match res {
            Ok(Some(due)) => {
                self.starts.last_start_us = Some(t0);
                self.starts.screen1 += 1;
                self.starts.screen1_cured += u32::from(on);
                self.job = Job::Aside { held, from, to };
                Step::Wait(due)
            }
            _ => {
                if held && !self.give_held(clock) {
                    return Step::Recovered;
                }
                Step::Idle
            }
        }
    }

    /// 2D's changes `rects` copied from the picture not shown into the
    /// one shown (screen 0 whenever a scene is open: C71 R-B; either with
    /// none, R115 part 2), both screens then holding the frame (the held
    /// frame dropped). If the copy stalls, the other picture is shown
    /// instead (whole: the 3D core idle, amendment P rule 4), the scene
    /// drawn again on the next frame, `false`.
    fn give_2d<C: Clock>(&mut self, rects: &[Rect], clock: &mut C) -> bool {
        let [s0, s1] = self.two_d.screens();
        let shown = self.two_d.front();
        let held = if shown == s0 { s1 } else { s0 };
        let ok = self.copy_screens(shown, held, rects, clock);
        if ok {
            self.two_d.keep_front();
        } else {
            self.two_d.flip();
            if let Some(s) = self.open_mut() {
                s.r.invalidate_all();
            }
        }
        ok
    }

    /// After 2D's changes reached screen 0: the scene's own changes, if
    /// any, start as a frame with nothing new from 2D would (both screens
    /// hold the frame now).
    fn after_2d<C: Clock>(&mut self, dirty: bool, clock: &mut C) -> Step {
        if !dirty {
            return Step::Shown;
        }
        let other = self.two_d.screens()[1];
        match self.plan_3d(true, &[], clock) {
            Some(Start::Screen1 { from, to }) => {
                match self.aside(other, false, (from, to), clock) {
                    Step::Idle => Step::Shown,
                    step => step,
                }
            }
            Some(Start::Hold) => {
                self.starts.held += 1;
                Step::Shown
            }
            Some(st) => match self.arm(st, clock) {
                Step::Idle => Step::Shown,
                step => step,
            },
            None => Step::Shown,
        }
    }

    /// 2D's frame held in screen 1 reaches screen 0 (on screen): its
    /// changes copied in, the held frame dropped (both screens then hold
    /// it); if the copy stalls, screen 1 is shown instead (whole; the 3D
    /// core is idle: amendment P rule 4), `false`.
    fn give_held<C: Clock>(&mut self, clock: &mut C) -> bool {
        let mut drawn = [Rect::default(); MAX_DIRTY];
        let n = self.two_d.drawn().len();
        drawn[..n].copy_from_slice(self.two_d.drawn());
        let [safe, other] = self.two_d.screens();
        if self.copy_screens(safe, other, &drawn[..n], clock) {
            self.two_d.keep_front();
            true
        } else {
            self.two_d.flip();
            false
        }
    }

    /// A render seen done (its time into the schedule) or hung (the
    /// schedule forgets: the next frame redraws everything).
    fn learn(&mut self, p: Poll, target: usize) {
        match p {
            Poll::Done(st) => {
                let t = &mut self.starts.render_by_target[target & 1];
                *t = (t.0.saturating_add(st.done_us), t.1 + 1);
                // Bounded both ways: the band's fast side from the last look
                // that saw the core running (C92).
                self.sched
                    .record_predicted(st.running_us, st.done_us, st.predicted_us);
                self.starts.last_render_us = Some(st.done_us);
                // K9: a list render's time beside its tiles by kind
                if let Some(t) = self.three_d.as_deref()
                    && self.compose_scene()
                {
                    let now = t.compose.stats.tiles;
                    let mut d = [0u16; 4];
                    for k in 0..4 {
                        d[k] = now[k].wrapping_sub(self.starts.costs_seen[k]) as u16;
                    }
                    self.starts.costs_seen = now;
                    let i = self.starts.costs_n as usize % 32;
                    self.starts.costs[i] = (st.done_us, d);
                    self.starts.costs_n = self.starts.costs_n.wrapping_add(1);
                } else {
                    // (R479: a client's scene, the switcher's cards: 8 to 22
                    // ms one frame to the next, today-0141, so no plan held:
                    // what was predicted for it, halved, and of what)
                    let i = self.starts.costs_n as usize % 32;
                    let half = |v: u32| (v / 2).min(0xFFFF) as u16;
                    self.starts.costs[i] = (
                        st.done_us,
                        [
                            half(st.predicted_us),
                            st.tiles as u16,
                            st.quads.min(0xFFFF) as u16,
                            target as u16,
                        ],
                    );
                    self.starts.costs_n = self.starts.costs_n.wrapping_add(1);
                }
                self.spike_guard = self.spike_guard.saturating_sub(1);
                let planned = core::mem::take(&mut self.planned_slow);
                if planned != 0 && st.running_us > planned {
                    self.starts.outran += 1;
                    self.spike_guard = scan::GUARD;
                }
            }
            Poll::Recovered => self.sched.reset(),
            Poll::Wait(_) | Poll::Idle => {}
        }
    }

    /// Microseconds until the next look at a 2D frame in flight.
    pub(crate) fn two_d_wait(&self) -> u32 {
        if self.two_d.ends_on_line() {
            TWO_D_LINE_US
        } else {
            TWO_D_POLL_US
        }
    }

    /// Drives the frame in flight (the staged commit: [`Self::poll`]).
    // Control code (the crate's profile builds it for size), but generic,
    // so compiled in the image's crate at its level: 7.6 KB at 3 in
    // rp-today; held to size here (ADR-0005 rule 8, R427's class).
    #[cfg_attr(target_os = "none", optimize(size))]
    fn poll_job<C: Clock>(&mut self, clock: &mut C) -> Step {
        match self.job {
            Job::None => Step::Idle,
            Job::Clear => self.clear_poll(clock),
            Job::Compose { at } => self.compose_landed(at, clock),
            Job::Commit { aside } => match self.commit_landed(aside) {
                Some(true) => Step::Idle,
                Some(false) => Step::Recovered,
                None => Step::Wait(clock.now_us().wrapping_add(TWO_D_POLL_US)),
            },
            Job::Flip { since, posted } => self.flip_2d(since, posted, clock),
            Job::TwoD => {
                let Some(at) = self.two_d.landed() else {
                    let done = self.two_d.poll();
                    return if self.two_d.landed().is_some() {
                        self.poll_job(clock)
                    } else if done {
                        // The engine is done and nothing landed to show: a
                        // frame captured into the renderer's layer B (an
                        // app's opening, a zoom), or one dropped. Its job
                        // ends here; waiting for a landing froze the
                        // screen with the loop running (R395, the apps kit
                        // run today-0013 on the X51v: every frame after
                        // the opening's first refused as busy).
                        self.job = Job::None;
                        Step::Idle
                    } else {
                        self.starts.two_d_looks = self.starts.two_d_looks.wrapping_add(1);
                        Step::Wait(clock.now_us().wrapping_add(self.two_d_wait()))
                    };
                };
                let mut drawn = [Rect::default(); MAX_DIRTY];
                let n = self.two_d.drawn().len();
                drawn[..n].copy_from_slice(self.two_d.drawn());
                self.job = Job::None;
                // A carry put off: screen 1's area level with screen 0's
                // before 2D's frame there is used (the scene is opaque, so
                // 2D's layer under it never shows).
                self.settle_carry(clock);
                let Some((area, opaque)) = self
                    .open()
                    .map(|s| (Rect::new(s.x, s.y, s.w, s.h), s.r.background().is_some()))
                else {
                    return self.two_d_alone(at, &drawn[..n], clock);
                };
                // 2D's layer under an opaque scene never shows (R110 run 3
                // on the X51v: copied into the shown screen it tore every
                // frame and the scene was drawn again for nothing); under a
                // translucent one it shows through, so the scene is drawn
                // again over it.
                let under = drawn[..n].iter().any(|r| !r.intersect(&area).is_empty());
                if under
                    && !opaque
                    && let Some(s) = self
                        .three_d
                        .as_deref_mut()
                        .and_then(|t| t.scene.as_mut().filter(|s| s.live))
                {
                    for r in &drawn[..n] {
                        s.r.invalidate(
                            i32::from(r.x) - i32::from(s.x),
                            i32::from(r.y) - i32::from(s.y),
                            i32::from(r.w),
                            i32::from(r.h),
                        );
                    }
                }
                let dirty = self.open().is_some_and(|s| s.r.dirty() != 0);
                // The 3D core draws only with screen 0 on screen (C71 ruling
                // R-B: screen 1 lies outside the safe region).
                let [safe, other] = self.two_d.screens();
                if at == safe {
                    // 2D drew into screen 0 while screen 1 is shown (the 3D
                    // core idle): the scene's area back from screen 1 first,
                    // so 2D's layer never shows there, then screen 0 shown
                    // whole.
                    if under && !self.copy_screens(safe, other, &[area], clock) {
                        return Step::Recovered;
                    }
                    self.two_d.flip();
                    self.two_d.settle();
                    if !dirty {
                        return Step::Shown;
                    }
                    return match self.plan_3d(true, &[], clock) {
                        Some(Start::Screen1 { from, to }) => {
                            // 2D's changes into screen 1 for the scene.
                            if !self.copy_screens(other, safe, &drawn[..n], clock) {
                                return Step::Recovered;
                            }
                            self.aside(other, false, (from, to), clock)
                        }
                        Some(Start::Hold) => {
                            self.starts.held += 1;
                            Step::Shown
                        }
                        Some(st) => match self.arm(st, clock) {
                            Step::Idle => Step::Shown,
                            step => step,
                        },
                        None => Step::Shown,
                    };
                }
                // 2D's frame held in screen 1, screen 0 shown: its changes
                // reach screen 0 only behind the scan (never as they land:
                // R110 run 3).
                if dirty && self.screen1_3d {
                    // 2D and the scene both changed: the scene renders into
                    // screen 1 with 2D's frame, and both are copied into
                    // screen 0 in one copy behind the scan, so they show in
                    // the same refresh (the ruling 2026-10-29 after R110
                    // run 4: a render behind the scan after 2D's own copy
                    // showed 2D a refresh before the scene, and ran 15
                    // frames a second where the copy ran 18), even where
                    // the scan could lead the render.
                    let mut rects = [Rect::default(); MAX_DIRTY + 1];
                    let k = copy_rects(&mut rects, area, &drawn[..n]);
                    // K9: frames whose 2D part rode the scene's copy, and
                    // the pixels that 2D part held
                    self.starts.with_2d.0 += 1;
                    self.starts.with_2d_last = [
                        drawn[..n].first().copied().unwrap_or_default(),
                        drawn[..n].get(1).copied().unwrap_or_default(),
                        area,
                    ];
                    self.starts.with_2d.1 = self.starts.with_2d.1.saturating_add(
                        drawn[..n]
                            .iter()
                            .map(|r| u32::from(r.w) * u32::from(r.h))
                            .sum(),
                    );
                    if let Some((from, to)) = self.copy_window(&rects[..k]) {
                        // Screen 1's area holds 2D's fresh layer where 2D
                        // drew under it: the scene draws those tiles again.
                        if under && let Some(s) = self.open_mut() {
                            for r in &drawn[..n] {
                                s.r.invalidate(
                                    i32::from(r.x) - i32::from(s.x),
                                    i32::from(r.y) - i32::from(s.y),
                                    i32::from(r.w),
                                    i32::from(r.h),
                                );
                            }
                        }
                        return self.aside(other, true, (from, to), clock);
                    }
                }
                // Where 2D drew under the area, screen 1 first gets the
                // scene's area from screen 0 (not shown, the 3D core idle),
                // so 2D's rectangles copied whole into screen 0 change
                // nothing there; the copy is then planned like the copy
                // fallback's (the copy proven tear-free, R110 runs 2-3).
                if under && !self.copy_screens(other, safe, &[area], clock) {
                    self.two_d.flip();
                    if let Some(s) = self.open_mut() {
                        s.r.invalidate_all();
                    }
                    return Step::Recovered;
                }
                let mut rects = [Rect::default(); MAX_DIRTY];
                let k = two_d_rects(&mut rects, &drawn[..n]);
                match self.copy_window(&rects[..k]) {
                    Some((from, to)) => {
                        self.job = Job::Copy2d { from, to };
                        self.poll_job(clock)
                    }
                    None => {
                        // No copy timed yet (or no window): at once, as
                        // before the fix; counted.
                        self.starts.two_d_now += 1;
                        self.starts.last_2d_line = Some(self.scan_line());
                        if !self.give_2d(&rects[..k], clock) {
                            return Step::Recovered;
                        }
                        self.after_2d(dirty, clock)
                    }
                }
            }
            Job::Copy2d { from, to } => {
                if let Some(wait) = self.reach_line(from, to, clock) {
                    return wait;
                }
                let line = self.scan_line();
                self.job = Job::None;
                let mut drawn = [Rect::default(); MAX_DIRTY];
                let n = self.two_d.drawn().len();
                drawn[..n].copy_from_slice(self.two_d.drawn());
                let mut rects = [Rect::default(); MAX_DIRTY];
                let k = two_d_rects(&mut rects, &drawn[..n]);
                self.starts.two_d_behind += 1;
                self.starts.last_2d_line = Some(line);
                if !self.give_2d(&rects[..k], clock) {
                    return Step::Recovered;
                }
                let dirty = self.open().is_some_and(|s| s.r.dirty() != 0);
                self.after_2d(dirty, clock)
            }
            Job::Armed { from, to, prepared } => {
                if let Some(wait) = self.reach_line(from, to, clock) {
                    return wait;
                }
                let line = self.scan_line();
                let safe = self.two_d.screens()[0];
                let Some(s) = self
                    .three_d
                    .as_deref_mut()
                    .and_then(|t| t.scene.as_mut().filter(|s| s.live))
                else {
                    self.job = Job::None;
                    return Step::Shown;
                };
                if !prepared {
                    Self::cures(s, false);
                }
                let target = Self::target(s, safe);
                let (e, mem) = self.two_d.parts();
                let t0 = clock.now_us();
                let due = if prepared {
                    s.r.start_prepared(&mut e.regs, clock)
                } else {
                    s.r.render(&mut e.regs, mem, clock, target)
                };
                self.after_3d();
                self.starts.last_line = Some(line);
                self.starts.last_window = Some((from, to));
                self.starts.last_start_us = Some(t0);
                self.starts.behind += 1;
                match due {
                    Ok(Some(due)) => {
                        self.job = Job::ThreeD;
                        Step::Wait(due)
                    }
                    _ => {
                        self.job = Job::None;
                        Step::Shown
                    }
                }
            }
            Job::Aside { held, from, to } => {
                let p = match self
                    .three_d
                    .as_deref_mut()
                    .and_then(|t| t.scene.as_mut().filter(|s| s.live))
                {
                    Some(s) => {
                        let (e, mem) = self.two_d.parts();
                        s.r.poll(&mut e.regs, mem, clock)
                    }
                    None => Poll::Idle,
                };
                self.after_3d();
                self.learn(p, 1);
                match p {
                    Poll::Wait(t) => return Step::Wait(t),
                    Poll::Recovered => {
                        // Screen 0 stays on screen, whole; held, 2D's frame
                        // goes into it instead (the area stale until the
                        // next frame, which the hang draws whole).
                        self.job = Job::None;
                        if held {
                            self.give_held(clock);
                        }
                        return Step::Recovered;
                    }
                    Poll::Done(_) | Poll::Idle => {}
                }
                // Rendered: the copy into screen 0 waits for its window.
                self.job = Job::Copy { held, from, to };
                self.poll_job(clock)
            }
            Job::Copy { held, from, to } => {
                if let Some(wait) = self.reach_line(from, to, clock) {
                    self.starts.copy_waits += 1;
                    self.starts.copy_window = (from as u16, to as u16);
                    return wait;
                }
                let line = self.scan_line();
                let Some(area) = self.open().map(|s| Rect::new(s.x, s.y, s.w, s.h)) else {
                    self.job = Job::None;
                    return Step::Shown;
                };
                // Screen 0 on screen: the area (and 2D's changes, held)
                // copied in behind the scan, in the planned order; both
                // screens then hold the frame.
                let mut drawn = [Rect::default(); MAX_DIRTY];
                let n = if held { self.two_d.drawn().len() } else { 0 };
                drawn[..n].copy_from_slice(&self.two_d.drawn()[..n]);
                let mut rects = [Rect::default(); MAX_DIRTY + 1];
                let k = copy_rects(&mut rects, area, &drawn[..n]);
                let [safe, other] = self.two_d.screens();
                self.job = Job::None;
                self.starts.last_copy_line = Some(line);
                if self.copy_screens(safe, other, &rects[..k], clock) {
                    if held {
                        self.two_d.keep_front();
                    }
                    Step::Shown
                } else {
                    // Screen 0 part-copied: screen 1, whole, is shown
                    // instead (the 3D core idle: amendment P rule 4); the
                    // stall draws the next frame whole.
                    if held {
                        self.two_d.flip();
                    } else {
                        self.two_d.flip_back();
                    }
                    Step::Recovered
                }
            }
            Job::ThreeD => {
                let (p, area) = match self
                    .three_d
                    .as_deref_mut()
                    .and_then(|t| t.scene.as_mut().filter(|s| s.live))
                {
                    Some(s) => {
                        let (e, mem) = self.two_d.parts();
                        (
                            s.r.poll(&mut e.regs, mem, clock),
                            Some(Rect::new(s.x, s.y, s.w, s.h)),
                        )
                    }
                    None => (Poll::Idle, None),
                };
                self.after_3d();
                self.learn(p, 0);
                if !matches!(p, Poll::Wait(_)) {
                    self.land_rows();
                }
                let mut shown = match p {
                    Poll::Wait(t) => return Step::Wait(t),
                    Poll::Recovered => Step::Recovered,
                    Poll::Done(_) | Poll::Idle => Step::Shown,
                };
                // The area carried into screen 1, so a later 2D frame
                // flipped there shows it current. If the copy stalls, the
                // frame on screen is still whole, but screen 1's area is
                // old: the stall draws the next frame whole, which renders
                // the scene again before anything is shown from screen 1.
                let put_off = self.steady
                    && shown == Step::Shown
                    && (self.open().is_some_and(|s| s.r.background().is_some())
                        || self.compose_scene());
                if put_off {
                    // Alike frames over an opaque background: the next one
                    // draws the area whole on screen 0 again; screen 1
                    // gets it when something needs it there.
                    self.carry_due = true;
                    self.starts.carries_put_off += 1;
                } else if let Some(area) = area {
                    self.carry_due = false;
                    let [safe, other] = self.two_d.screens();
                    if !self.copy_screens(other, safe, &[area], clock) {
                        shown = Step::Recovered;
                    }
                }
                self.job = Job::None;
                shown
            }
        }
    }

    /// The 2D engine's stream restarts after a reset the 3D renderer made
    /// (the reset is the whole MBX's).
    fn after_3d(&mut self) {
        let Some(s) = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))
        else {
            return;
        };
        if s.r.core_resets() != s.resets {
            s.resets = s.r.core_resets();
            self.two_d.parts().0.after_core_reset();
        }
    }

    /// When idle at `now_us`: the 3D clock off once unused for a while.
    pub fn idle(&mut self, now_us: u32) -> bool {
        if self.job != Job::None {
            return false;
        }
        let Some(s) = self
            .three_d
            .as_deref_mut()
            .and_then(|t| t.scene.as_mut().filter(|s| s.live))
        else {
            return false;
        };
        let (e, _) = self.two_d.parts();
        s.r.idle(&mut e.regs, now_us)
    }
}

/// 2D's changes `drawn`, top first, any one inside another left out, into
/// `out`; how many (R110 run 3's fix: copied into the shown screen 0
/// behind the scan).
fn two_d_rects(out: &mut [Rect; MAX_DIRTY], drawn: &[Rect]) -> usize {
    let drawn = &drawn[..drawn.len().min(MAX_DIRTY)];
    let mut n = 0;
    for (i, &r) in drawn.iter().enumerate() {
        let inside = |o: &Rect| o.intersect(&r) == r;
        let covered = drawn
            .iter()
            .enumerate()
            .any(|(j, o)| j != i && inside(o) && (j < i || *o != r));
        if !covered && r.w != 0 && r.h != 0 {
            out[n] = r;
            n += 1;
        }
    }
    rp_draw::sort_small(&mut out[..n], |r| (r.y, r.x));
    n
}

/// The fallback's copy (R20): the scene's `area` and 2D's `held` changes,
/// top first (each copied top down, so the whole copy runs down the
/// screen), any one inside another left out (a whole-screen 2D frame
/// holds the area: copied twice, the area's second copy would land after
/// the scan came round), into `out`; how many.
fn copy_rects(out: &mut [Rect; MAX_DIRTY + 1], area: Rect, held: &[Rect]) -> usize {
    let held = &held[..held.len().min(MAX_DIRTY)];
    let mut n = 0;
    for (i, &r) in held.iter().chain([area].iter()).enumerate() {
        let inside = |o: &Rect| {
            o.x <= r.x
                && o.y <= r.y
                && u32::from(o.x) + u32::from(o.w) >= u32::from(r.x) + u32::from(r.w)
                && u32::from(o.y) + u32::from(o.h) >= u32::from(r.y) + u32::from(r.h)
        };
        // Inside an earlier one, or strictly inside a later one.
        let covered = held
            .iter()
            .chain([area].iter())
            .enumerate()
            .any(|(j, o)| j != i && inside(o) && (j < i || *o != r));
        if !covered && r.w != 0 && r.h != 0 {
            out[n] = r;
            n += 1;
        }
    }
    rp_draw::sort_small(&mut out[..n], |r| (r.y, r.x));
    n
}

#[cfg(test)]
mod tests;
