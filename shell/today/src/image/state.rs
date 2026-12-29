//! The shell loop's state (R787a(3)): what `fn main` made before its loop
//! and every pass reads or changes, gathered so each job of the loop
//! borrows it as one value rather than tens of references.

#[allow(clippy::wildcard_imports)]
use super::*;

/// A flick's fade to Today, for its line in the run log (R1197): times in
/// ticks.
#[derive(Clone, Copy, Default)]
pub(super) struct Flight {
    /// The refreshes it has changed.
    pub steps: u32,
    /// When the last was, and the longest time between two.
    pub last: u32,
    pub worst: u32,
    /// Steps that came later than one refresh after the last.
    pub late: u32,
    /// The bars drawn on in it: how often, the most of the CPU's time one
    /// took, and the steps the engine still had the one before.
    pub bars: u32,
    pub bars_worst: u32,
    pub bars_held: u32,
}

/// The loop's state: one field per local `fn main` made for it.
#[allow(clippy::struct_excessive_bools)]
pub(super) struct Loop<'a> {
    pub(super) t_image: u32,
    pub(super) wall: &'a mut WallScratch,
    pub(super) stream_buf: &'a mut [u8],
    pub(super) snap_file: &'a mut [u8],
    pub(super) map_file: &'a mut [u8],
    pub(super) map_scratch: &'a mut [u8],
    pub(super) org_buf: &'a mut [u8],
    /// The program a press is reading in (`None` while it is lent).
    pub(super) coming: Option<&'a mut rp_today::program::Coming>,
    pub(super) game_file: &'a mut [u8],
    pub(super) prog_scratch: &'a mut [u8],
    pub(super) recording: &'a mut Recording,
    pub(super) net_buf: &'a mut [u8],
    /// When the radar's memory was last refused (os-slim R3).
    pub(super) radar_refused: Option<u64>,
    /// The radar's memory while the kernel has it (os-slim R3).
    pub(super) radar_lent: Option<crate::image::weather::RadarLent>,
    pub(super) wallpaper: &'a mut [u8],
    pub(super) layers_of: Option<crate::image::weather::MapOf>,
    pub(super) coloured: Option<(crate::image::weather::MapOf, rp_weather::maplayers::Look)>,
    pub(super) banded: Option<usize>,
    pub(super) band_pool: rp_today::rain::BandPool<rp_graphics::Handle>,
    /// The rounds of room the radar has taken since it opened
    /// (`rp_today::rain::ROUNDS`).
    pub(super) band_rounds: u8,
    /// Composed frames that gave way to the loop's frame since the radar
    /// opened (R1009: heavy rain composes as the loop comes round).
    pub(super) gave_way: u32,
    /// The radar loop's state last logged (R1009).
    pub(super) loop_said: Option<u64>,
    pub(super) sky_logged: Option<((bool, &'static str, u8, bool, u8, u8), u64, u32, u32)>,
    pub(super) sky_log_gap: u64,
    pub(super) sky_log_pace: u32,
    pub(super) no_band_room: bool,
    pub(super) pages_lent: u8,
    pub(super) page_job: Option<(pages::PageJob, usize, u32, bool)>,
    pub(super) list_room_seen: u32,
    pub(super) list_rounds: u8,
    pub(super) filling: Option<usize>,
    pub(super) gclock: TickClock,
    pub(super) compare_frame: bool,
    pub(super) compose_seen: rp_today::logpace::Compose,
    /// K9: the 3D renders seen between two "3d list" lines (the last
    /// start seen, count, summed us, worst us, past a refresh).
    pub(super) compose_renders: (u32, u32, u32, u32, u32),
    /// K9: `frame_moving`'s time since that line (count, summed us, worst).
    pub(super) compose_cpu: (u32, u32, u32),
    /// K9: the loop's frame was built while the engine was busy (its rows
    /// drawn ahead), to be handed in as it is.
    pub(super) frame_prepared: bool,
    /// K9: rows drawn ahead since the last "3d list" line.
    pub(super) rows_ahead: u32,
    /// R813: the last frame's list may have rows the 2700G doesn't hold
    /// yet: drawn in the passes nothing else wants.
    pub(super) rows_cold: bool,
    /// The list's window being filled at rest (`draw::filling_line`).
    pub(super) ring_fill: (u32, u32, [u32; 5]),
    /// R813: the last frame's list (its window and offset), when it was
    /// handed in, and whether it had moved since the frame before.
    pub(super) list_at: (Option<(rp_draw::Rect, i32)>, u64),
    pub(super) list_moved: bool,
    /// R524: slides handed back at the last "slid list" line.
    pub(super) slides_seen: u32,
    /// R524: the last reason a slide was refused, as logged.
    pub(super) slide_why: Option<u8>,
    /// R813: when the song's levels were last told to the shell.
    pub(super) levels_at: u32,
    /// K9: aside frames and copy waits at the last "3d list" line.
    pub(super) copy_seen: (u32, u32, u32, u32, u32),
    /// K9: the replay's touch in progress (samples, start ms, first raw).
    pub(super) replay_stroke: (u32, u64, (u16, u16)),
    /// K9: whether the shell wanted a frame at the last pass (the trace's 21).
    pub(super) want_seen: bool,
    /// K9: the render costs' count at the last "3d costs" line.
    pub(super) costs_said: u32,
    /// K9's trace: the engine's job changes (us, job), a ring.
    pub(super) jobs_seen: [(u32, u8); 96],
    pub(super) jobs_seen_n: u32,
    /// K9: the last checkpoint's time in the loop's pass (us).
    pub(super) mark_t: u32,
    /// The checkpoint before in ticks, and where an app's window opening or
    /// closing spends its time by them.
    pub(super) mark_ticks: u32,
    pub(super) glide: rp_today::logpace::Glide,
    /// The longest stretch of a pass since the last frame handed in (us,
    /// its checkpoint: [`trace_mark`]'s), and the movement's late frames
    /// (over 50 ms): when (ms), how late (us) and that stretch.
    pub(super) mark_worst: (u32, u8),
    pub(super) late: [(u32, u32, u32, u8); 5],
    pub(super) late_n: u8,
    pub(super) jobs_seen_last: u8,
    /// K9: the service's copy-wait and idle sums at the last line.
    pub(super) check_seen: u32,
    /// When the screen last moved or was touched (ms): R840's check in a
    /// kit waits for half a second of quiet.
    pub(super) moved_ms: u32,
    /// Tiles found wrong and healed by a whole redraw (R840).
    pub(super) check_healed: u32,
    pub(super) checks: u32,
    pub(super) check_tiles: u32,
    pub(super) check_wrong: u32,
    /// What has put the 3D check off so far (R803), a bit each.
    pub(super) check_held: u8,
    pub(super) check_lines: u32,
    pub(super) keeper: rp_today::Keeper,
    pub(super) def_load: Option<FileLoad>,
    pub(super) def_index: Option<rp_today::PackIndex>,
    pub(super) def_failed: bool,
    /// R995: the default pack in RAM was read from a card (not the dock's
    /// relay), so a game may drop it and the loop read it again.
    pub(super) def_on_card: bool,
    pub(super) relay_got: Option<usize>,
    pub(super) relay_failed: bool,
    pub(super) chosen: Option<(u8, rp_today::PackIndex)>,
    /// The chosen pack's packed picture, in the default pack's spare end.
    pub(super) tail: rp_today::Tail,
    pub(super) snap_tried: bool,
    pub(super) snap_key: Option<rp_today::snap::Key>,
    pub(super) snap_len: usize,
    pub(super) snap_step: SnapStep,
    pub(super) look_key: (u8, bool),
    pub(super) pack_shown: u8,
    pub(super) cf: &'a mut Option<(crate::image::Card, u32)>,
    pub(super) card_tried: bool,
    /// When a pack was last read ahead (`askcache::AHEAD`), in ms.
    pub(super) ahead_at: u64,
    pub(super) sound_step: (u8, u32),
    pub(super) radio_light: u8,
    pub(super) org: Option<rp_today::organiser::Files>,
    /// While [`Self::org`] is none: when the card is asked again (none on
    /// the parity walk, whose records are nobody's).
    pub(super) org_unkept: Option<rp_today::organiser::Unkept>,
    pub(super) org_load: (usize, u32),
    pub(super) org_saved: (u32, u32),
    pub(super) org_stall_logged: bool,
    /// The card's number, by which LegacySync knows it.
    pub(super) org_card: u32,
    pub(super) wall_id: u32,
    pub(super) swap_place: Option<(rp_today::swapfile::Place, u32)>,
    pub(super) sys: SysTodo,
    pub(super) rc: ClientId,
    pub(super) ring3d: Option<pages::Ring>,
    pub(super) warm: Warm,
    pub(super) face_card: Option<Option<rp_today::facecard::Kept>>,
    pub(super) graph_key: Option<u32>,
    pub(super) chart_key: Option<u32>,
    pub(super) page_light: [Option<bool>; 3],
    pub(super) last_light: bool,
    pub(super) backlight: Option<(rp_drv_pxa_pwm::Backlight<rp_hal_pxa27x::Mmio>, u32)>,
    pub(super) backlight_on: u32,
    pub(super) standby_slow: bool,
    pub(super) turbo_was: bool,
    pub(super) drawn_light: Option<bool>,
    pub(super) shown_tab: Option<u8>,
    pub(super) planes_lost: bool,
    pub(super) revealing: bool,
    pub(super) reveal_t0: u64,
    pub(super) reveal_c0: u32,
    /// K9: the Reveal's clock started again from its first frame shown
    pub(super) reveal_started: bool,
    pub(super) reveal_gaps: [u32; 32],
    pub(super) reveal_n: usize,
    pub(super) reveal_last: u32,
    pub(super) reveal_done: u32,
    pub(super) reveal_staged: u32,
    pub(super) reveal_split: (u32, u32),
    pub(super) reveal_eng: [u32; 8],
    pub(super) reveal_cpu: (u32, u32, u32),
    pub(super) opens: u32,
    pub(super) movements_quiet: u32,
    pub(super) repaints: u32,
    /// The lyrics' slow roll, graded (R1064).
    pub(super) roll: rp_today::roll::Roll,
    /// What pages move by themselves, graded (R1111).
    pub(super) own: rp_today::own::Own,
    pub(super) slow_alike: u32,
    pub(super) slow_alike_worst: u32,
    pub(super) slow_last: Option<(rp_shell::Screen, u32, u32)>,
    pub(super) screen_logged: (rp_shell::Screen, u8, u8),
    pub(super) trace: &'a mut [u32],
    pub(super) trace_n: usize,
    pub(super) trace_on: bool,
    pub(super) trace_tail: u32,
    pub(super) trace_end: Option<usize>,
    pub(super) last_line: u32,
    pub(super) trace_due: bool,
    pub(super) bar_next: u64,
    pub(super) bar_last: Option<(&'a str, (u32, u32, u32, u32))>,
    pub(super) bar_logged: u32,
    pub(super) meant: (u16, u16, u16, u16, u16),
    pub(super) retire: Option<rp_graphics::Handle>,
    pub(super) back_from_kept: Option<(bool, usize)>,
    /// A flick's fade to Today running (R1197).
    pub(super) flight: Option<Flight>,
    pub(super) away_quiet_since: u64,
    pub(super) ahead_for: Option<(u64, bool)>,
    pub(super) no_room: [Option<(u32, (u32, u32))>; 3],
    pub(super) pages_check: bool,
    /// The station's dials still being painted: no page is made ahead
    /// without them.
    pub(super) dials_due: bool,
    /// The OS's own sound as it starts still to begin, once (R860).
    pub(super) own_due: bool,
    /// The startup screen is up, Today not yet shown (R860).
    pub(super) splash: bool,
    /// The room its globe is made in, the kernel's while none shows.
    pub(super) globe: super::splash::Room,
    /// The way out has begun: when, and the frames shown by then (R860).
    pub(super) stopping: Option<(u64, u32)>,
    pub(super) input_ms: u64,
    pub(super) switches: switches::Switches,
    pub(super) audio_found: Option<(u16, u16)>,
    pub(super) spare_cpld: Option<rp_audio_x51v::BoardCpld>,
    pub(super) song_info: &'a mut Option<(u8, rp_today::cardfiles::Song)>,
    pub(super) wifi: Option<&'a mut crate::oswifi::Wifi>,
    /// USB keyboards and mice (none in a normal image).
    pub(super) usb: Option<&'static mut super::usbhost::UsbIn>,
    pub(super) keys_irq: rp_hal_pxa27x::rt::IrqLine,
    pub(super) key_events: Keys,
    pub(super) gauge: crate::osbatt::Gauge,
    pub(super) heat: crate::osbatt::Heat,
    pub(super) rate_was: Option<bool>,
    pub(super) batt_odd: bool,
    pub(super) fuel: rp_drv_battmeter::fuel::Fuel,
    pub(super) net: Option<crate::image::Net>,
    pub(super) link_down_since: Option<u64>,
    pub(super) link_configured: bool,
    pub(super) link_said_down: bool,
    pub(super) recorded: u32,
    pub(super) irq_seen: bool,
    pub(super) last_ticks: u32,
    pub(super) sub_ms: u32,
    pub(super) auto_game: bool,
    pub(super) auto_back_ms: Option<u64>,
    pub(super) auto_app: Option<u8>,
    pub(super) kept_moving_ms: u64,
    pub(super) clock_ms: i64,
    pub(super) minute_shown: i64,
    pub(super) pc_time: Option<(i64, i32)>,
    pub(super) clock_owed: Option<[u8; rp_today::clock::KEPT_LEN]>,
    /// This unit's crystal (R1310), and the counter with the local time (ms)
    /// it stood at when the clock was last known right.
    pub(super) clock_rate: rp_today::clock::Rate,
    pub(super) clock_mark: Option<(u32, i64)>,
    pub(super) clock_anchored: bool,
    pub(super) latency: &'a mut Latency,
    pub(super) settle: &'a mut Latency,
    pub(super) pen_edge: &'a mut Latency,
    pub(super) key_edge: &'a mut Latency,
    /// The last press's edge, in timer ticks (the standby screen's wake is
    /// timed from it).
    pub(super) key_at: Option<u32>,
    /// Whether standby was on at the loop's last turn.
    pub(super) standby_was: bool,
    /// The screen's two gamma tables undimmed (once the backlight is first set),
    /// and the picture's part of the brightness it holds, in 256ths.
    pub(super) gamma: Option<[[u32; rp_drv_mbx_display::scanout::GAMMA_ENTRIES]; 2]>,
    pub(super) picture_on: u32,
    pub(super) queueing: &'a mut Latency,
    pub(super) to_flip: &'a mut Latency,
    pub(super) period: &'a mut Latency,
    pub(super) burst_engine: &'a mut Latency,
    pub(super) burst_period: &'a mut Latency,
    pub(super) burst: Option<(u64, u64)>,
    pub(super) burst_ticks: u32,
    pub(super) want_ticks: Option<u32>,
    pub(super) burst_idle: u32,
    /// The pen was down as the movement's last frame was drawn: the wait for
    /// its lift is the stylus's (an icon pressed 250 ms read as an opening's
    /// worst frame, 265 ms, card log 0131).
    pub(super) burst_pen: bool,
    pub(super) burst_cost: [u32; super::cost::N],
    pub(super) burst_kind: u8,
    /// The finger's own frames, whatever else the page draws by itself.
    pub(super) drag: rp_today::logpace::Drag,
    /// The pen's moves by the last frame ([`Self::burst_moves`]).
    pub(super) drag_moves: u32,
    /// Movements that met their target with a frame under 30 fps, the
    /// worst such frame (us) and its movement's start (ms).
    pub(super) dips: (u32, u32, u32),
    pub(super) burst_down: u32,
    pub(super) burst_moves: u32,
    pub(super) burst_held: [u32; 4],
    /// K9: the engine-held passes by the job holding them (`job_kind`)
    pub(super) burst_jobs: [u16; 9],
    pub(super) backdrop_shown: Option<rp_weather::maplayers::Look>,
    /// Under Radar's page: its map, not the water that waits for it.
    pub(super) map_up: bool,
    pub(super) burst_bg_px: u64,
    pub(super) burst_rows: u32,
    pub(super) burst_reused: u32,
    /// R817: its frames' parts summed (us): the list built, what is made
    /// ready, the graphics service, the lines after; the frames; and the 2D
    /// engine's share of the service (us) and its blits (R1183).
    pub(super) burst_parts: [u32; 7],
    /// The 3D compose's list rows drawn and its frames as the movement
    /// began ([`rp_graphics::compose::Stats`]; R813).
    pub(super) burst_list: [u32; 2],
    /// The rows' time by then ([`rp_graphics::compose::Stats::spent`]).
    pub(super) burst_spent: [u32; rp_graphics::compose::SPENT],
    pub(super) frames: u32,
    pub(super) pics_missed: u32,
    pub(super) commits_busy: u32,
    pub(super) cpu_missed_seen: u32,
    pub(super) missed_said: Option<(rp_app::Pic, rp_draw::pics::Miss)>,
    pub(super) missed_lines: u32,
    pub(super) overflow_logged: bool,
    pub(super) draw_us_worst: u32,
    pub(super) app_open: Option<(u64, u32, u32)>,
    pub(super) open_planes: bool,
    pub(super) closing: bool,
    pub(super) draw_worst_at: (u64, rp_shell::Screen, u8, bool),
    pub(super) last_frame_us: u32,
    pub(super) landed_ticks: Option<u32>,
    pub(super) phantom: u32,
    pub(super) found_by_irq: u32,
    pub(super) found_by_poll: u32,
    pub(super) trail: &'a mut rp_today::trail::Trail,
    pub(super) window_lit: Option<rp_graphics::Handle>,
    pub(super) window_pic: Option<rp_graphics::Handle>,
    pub(super) window_key: Option<rp_app::aurora::Backdrop>,
    pub(super) ahead_us: u32,
    pub(super) ahead_passes: u32,
    pub(super) ahead_ok: bool,
    pub(super) windowless: &'a mut [(u32, [(u16, u16, u32); 3], usize, Option<(u32, u32)>); 16],
    pub(super) windowless_n: usize,
    pub(super) no_window_seen: u32,
    pub(super) radio_us: (u32, u32, u32, u32),
    /// R848: the pages made ahead since the last answer: their passes' us
    /// and the longest pass (O12c's slice, to name it in a slow answer).
    pub(super) page_ahead_us: (u32, u32),
    pub(super) look_seen: [[u32; 4]; 2],
    pub(super) look_wrong: u32,
    pub(super) look_unknown: u32,
    pub(super) look_last: Option<bool>,
    pub(super) queue_worst: u32,
    pub(super) wait_worst: u32,
    pub(super) engine_worst: u32,
    pub(super) rebuilds: u32,
    pub(super) replay_until: Option<u64>,
    pub(super) replay_last: Option<u32>,
    pub(super) z_touch: Zone,
    pub(super) z_filter: Zone,
    pub(super) z_shell: Zone,
    pub(super) z_compositor: Zone,
    /// A forecast answer to keep on the card at a still pass (R892): its
    /// file's length at the front of the answer's buffer, when it came.
    pub(super) forecast_owed: Option<(usize, u64)>,
    /// Its place on the card while it is written a step a pass, the time
    /// spent so far and the longest step (us).
    pub(super) forecast_run: (rp_today::fcard::Run, u32, u32),
    /// The renderer's `depth_ticks` at the last frame (R877).
    pub(super) depth_seen: u32,
}
