//! The input jobs of the shell's loop (R787a, out of `fn main`): the
//! buttons' events and what the pen's and buttons' actions do.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The buttons as Windows Mobile programs see them: each event's action
/// (an app to open, the music's keys while a song plays, the shell's own),
/// what changed timed like a touch's answer.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn keys_pass(
    ls: &mut Loop<'static>,
    now_ms: u64,
    scan: &rp_drv_pxa_keypad::Scan,
    shell: &mut Shell,
    music_on: bool,
    media: &mut Option<&'static [u8]>,
    back: &mut bool,
    key_act: &mut Action,
    key_redraw: &mut bool,
) {
    ls.key_events.update(now_ms as u32, *scan, &mut |e| {
        let screen = shell.screen().name();
        // looked up only for a program button pressed with a song
        // loaded (never per pass: the music's own loop)
        let place = match key_of(e.vk) {
            Some(Key::Calendar) => 5,
            Some(Key::Contacts) => 6,
            Some(Key::Record) => 7,
            _ => 0,
        };
        let mut buttons = [0u8; 8];
        if music_on
            && place > 0
            && let Some(s) = shell.pim()
        {
            let _ = rp_app::menu::load_from(s, b"Music", &mut buttons);
        }
        let job = buttons[place];
        // (an alarm ringing over the lock takes every button: R1182)
        if music_on && job > 0 && !shell.alarm_on_lock() {
            if e.kind == Kind::Down {
                *media = Some(match job {
                    1 => b"pause",
                    2 => b"next",
                    3 => b"back",
                    _ => b"stop",
                });
            }
            return;
        }
        match key_of(e.vk) {
            Some(k @ (Key::Enter | Key::Home)) if e.kind == Kind::Hold => {
                // (the on-screen keyboard's accents, R1128; the open apps,
                // R1197)
                if shell.input(Input::Held(k)) == Action::Redraw {
                    *key_redraw = true;
                }
            }
            Some(Key::Enter) if matches!(e.kind, Kind::Up { .. }) => {
                ls.input_ms = now_ms;
                // (an alarm's hold over the lock ends, R1182; and, not held,
                // the bar's keyboard button is tapped by the D-pad)
                *key_redraw |= shell.enter_up();
                if matches!(e.kind, Kind::Up { after_hold: false })
                    && shell.input(Input::Lifted(Key::Enter)) == Action::Redraw
                {
                    *key_redraw = true;
                }
                // The centre let go: the carousel opens a card on the lift,
                // so that a press held can lift the card instead (R1146).
                match shell.centre(false) {
                    a @ (Action::OpenProgram(_) | Action::Changed(_)) => *key_act = a,
                    Action::Redraw => *key_redraw = true,
                    _ => {}
                }
            }
            Some(k) if matches!(e.kind, Kind::Down | Kind::Repeat) => {
                ls.trail
                    .push(now_ms as u32, rp_today::trail::What::Key(k.name()), screen);
                ls.input_ms = now_ms;
                let act = match k {
                    Key::Enter => shell.centre(true),
                    k => shell.input(Input::Key(k)),
                };
                match act {
                    Action::BackToLoader => *back = true,
                    a @ (Action::OpenProgram(_)
                    | Action::Changed(_)
                    | Action::Game(_)
                    | Action::OldGame(_)
                    | Action::Recorder(_)) => *key_act = a,
                    Action::Redraw => *key_redraw = true,
                    _ => {}
                }
            }
            None if e.kind == Kind::Down => {
                ls.trail
                    .push(now_ms as u32, rp_today::trail::What::Unused(e.vk), screen);
            }
            _ => {}
        }
    });
}

/// A step of a game's start on the cards before it is taken (R1505): a
/// device that stops dead in it names the step after the reset. The run of
/// 2026-12-31 stopped somewhere in this half second, and its log, written
/// when the shell next had time, could not say where. A few ms each.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn game_step(what: &str) {
    let _ = rp_logln!(RunLog, "game: start: {what}");
    rp_hal_x51v::cardsink::flush();
    rt::check_in();
}

/// What the pen's or a button's action does (open, back, a game, the
/// carousel, the system's asks): true when the pass ends here (the loop
/// starts the next at once).
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn act_pass(
    act: &Action,
    back: &mut bool,
    cal: &mut Calibration,
    pending: &mut Option<u32>,
    since: u32,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    pc: Option<rp_graphics::ClientId>,
    pages: &mut [Option<(rp_graphics::Handle, u32)>; 3],
    now_ms: u64,
    serve_now: &mut bool,
    card: &mut Option<(crate::image::Card, u32)>,
    cpu: &mut rp_gfx::render::CpuRenderer<'_>,
    gpio: &rp_audio_x51v::SharedGpio,
    pen_irq: &mut rp_hal_pxa27x::rt::IrqLine,
    radar_job: &mut Option<crate::image::weather::Job>,
    radar: &mut Option<RadarMem>,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    def_file: &mut [u8],
) -> bool {
    match *act {
        Action::BackToLoader => *back = true,
        Action::Calibrated(c) => {
            super::align::done(*cal, c, shell.aligned());
            *cal = c;
            let _ = rp_logln!(
                RunLog,
                "calibrated: a {} b {} c {} d {} e {} f {} (screen = (a rx + b ry + c) / 65536, (d rx + e ry + f) / 65536)",
                c.a,
                c.b,
                c.c,
                c.d,
                c.e,
                c.f
            );
            pending.get_or_insert(since);
        }
        Action::Redraw => {
            pending.get_or_insert(since);
        }
        Action::WallpaperDepth { dithered } => {
            // The frame in flight may be reading the wallpaper.
            while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
            let t0 = rt::ticks();
            let depth = if dithered { Depth::Rgb565 } else { Depth::Full };
            rp_today::load_wallpaper(gfx.two_d(), ls.wallpaper, depth, ls.wall);
            shell.set_wall(ls.wall.found());
            gfx.two_d().wallpaper_changed();
            let _ = rp_logln!(
                RunLog,
                "compare: {WALL_NAME} at {}, {}: converted in {} us",
                // Since ADR-0023's L1 the wallpaper is kept as
                // RGB565: the other side is plain 16 bits (quality
                // audit C48), no longer 32.
                if dithered {
                    "16-bit dithered"
                } else {
                    "16-bit plain (truncated)"
                },
                if shell.wallpaper_only() {
                    "wallpaper only"
                } else {
                    "Today screen"
                },
                rt::ticks().wrapping_sub(t0) / 13 * 4
            );
            ls.compare_frame = true;
            pending.get_or_insert(since);
        }
        Action::OpenProgram(n) => {
            if shell.drop_behind() {
                let _ = rp_logln!(
                    RunLog,
                    "carousel: the page behind Today let go for a program"
                );
            }
            // Room for the app's moving lists before its first
            // frame (R559: lent only on a refusal, each opening's
            // first drag frame went by the 2D path, emu-apps).
            // Android trims what isn't on screen as an app comes to
            // the front; ours lends Hourly's picture (not the page
            // shown) when the pool can't hold the compose's 3 MiB.
            // (the screen kept as this press began, the ring not lifted)
            if let Some(r) = ls.ring3d.as_mut() {
                r.lift_drop(gfx);
            }
            // A page part way made goes first: nobody has seen it.
            let short = |(free, largest): (u32, u32)| free < 3 << 20 || largest < 1 << 20;
            if let Some(pc) = pc
                && short(gfx.pool_room())
            {
                let _ = super::draw::part_made_lent(gfx, pc, ls);
            }
            let (free, largest) = gfx.pool_room();
            if let Some(pc) = pc
                && short((free, largest))
                && ls.shown_tab != Some(1)
                && let Some((h, k)) = pages[1].take()
            {
                while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
                if gfx.free_picture(pc, h).is_ok() {
                    ls.pages_lent |= 1 << 1;
                    ls.pages_check = true;
                    ls.list_rounds = 1;
                    let _ = rp_logln!(
                        RunLog,
                        "list: room made as an app opens at {now_ms} ms (the pool {free} bytes free, its largest block {largest}): the pages lent their pictures: {:#05b} (Hourly 0b010)",
                        ls.pages_lent
                    );
                } else {
                    pages[1] = Some((h, k));
                }
            }
            ls.warm.card = None;
            let programs = rp_today::program::PROGRAMS;
            let ni = usize::from(n).min(programs.len() - 1);
            let (name, stem) = programs[ni];
            // R779 M5: kept warm, it carries on where it was (no
            // card read, no layout) when it can; R788: its pictures kept
            // only on the card read back first.
            if shell.is_warm(n) {
                frozen_bring_back(card, ls.cf, shell, n);
                // its own memory too, if it was put away (O5 P5); lost, it
                // opens fresh
                if !rooms::bring(shell, ni, ls.prog_scratch) {
                    shell.drop_warm(n);
                }
            }
            if resume_warm(shell, n, name) {
                *serve_now = true;
                pending.get_or_insert(since);
                return true;
            }
            let t0 = rt::ticks();
            // what the press read ahead (M3b), the rest now
            let came = match ls.coming.as_deref_mut() {
                Some(coming) => rooms::place(
                    shell,
                    (ni, pack_read(ni, stem)),
                    coming,
                    card,
                    (&mut *ls.game_file, &mut *ls.prog_scratch),
                ),
                None => rooms::Came::none(),
            };
            let (ahead, read_us) = (came.ahead, came.read_us);
            let mut opening = rp_app::Opening::new(shell.today_days());
            opening.intent = shell.take_intent();
            opening.system = shell.system();
            match came.placed {
                Some(Ok(placed)) => {
                    if !walled::open(ni, placed, &mut opening) {
                        opening_fault();
                        opening.program = None;
                    }
                    match opening.program.take() {
                        Some(p) => {
                            let _ = rp_logln!(
                                RunLog,
                                "program: {name} read in {read_us} us ({} bytes, {ahead} of them read ahead on the press), loaded in {} us; its place on the card {}",
                                came.bytes,
                                rt::ticks().wrapping_sub(t0) / 13 * 4 - read_us,
                                place_said(ni)
                            );
                            let t1 = rt::ticks();
                            shell.open_program_n(n, p);
                            let opened = rt::ticks().wrapping_sub(t1) / 13 * 4;
                            super::system::AGAIN.with(rp_today::again::Again::opened);
                            let a = AHEAD_SEEN.with(|s| *s);
                            let w = WAIT_SEEN.with(|w| *w);
                            let _ = rp_logln!(
                                RunLog,
                                "program: {name} started in {opened} us; the press's read: {} sleeps saw it, {} found the card log programming, {} too short (the most left {} us), the last wait {} ms (why {:#b})",
                                a[0],
                                a[1],
                                a[2],
                                a[3],
                                w & 0xFFFF,
                                w >> 16
                            );
                            super::player::log_why_say();
                            if crate::storage::on() {
                                let c = crate::storage::by_class();
                                let _ = rp_logln!(
                                    RunLog,
                                    "storage: the worker's turns since the last program, by class (count, us in all, longest us): programs {:?}, songs {:?}, card log {:?}",
                                    super::Seq(&c[0]),
                                    super::Seq(&c[1]),
                                    super::Seq(&c[2])
                                );
                            }
                            *serve_now = true;
                        }
                        None => {
                            let _ = rp_logln!(
                                RunLog,
                                "program: {name} refused to open: the shell's shapes {:?}, the program's {:?}",
                                super::Seq(&opening.layout),
                                super::Seq(&opening.theirs)
                            );
                            shell.tell("This app needs updating");
                        }
                    }
                }
                Some(Err(why)) => {
                    let _ = rp_logln!(RunLog, "program: {name} not loaded: {why:?}");
                    shell.tell(if why == rp_today::program::Refused::NoMemory {
                        "Not enough memory for this app"
                    } else {
                        "This app's file is damaged"
                    });
                }
                None => {
                    let _ = rp_logln!(RunLog, "program: {name}: no file on the card");
                    shell.tell("This app isn't on the card");
                }
            }
            pending.get_or_insert(since);
        }
        Action::Recorder(r) => {
            use rp_shell::recorder::RecAct;
            // The frame in flight may be reading the card's buffers.
            while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
            match r {
                RecAct::Start => {
                    // (the tap answered first: `rec_due`)
                    ls.recording.asked = Some(now_ms);
                }
                RecAct::Stop => {
                    // The faces still owed read out whole first.
                    if let Some(rr) = ls.ring3d.as_mut() {
                        rec_carousel(
                            &mut *ls.recording,
                            card,
                            rr,
                            gfx,
                            true,
                            true,
                            now_ms,
                            ls.map_scratch,
                        );
                    }
                    rec_stop(&mut *ls.recording, card, shell, now_ms);
                }
                RecAct::Delete => rec_delete(&mut *ls.recording, card),
            }
            pending.get_or_insert(since);
        }
        Action::Changed(c) => {
            use rp_app::system::{Change, Desktop};
            match c {
                // The picture: the wallpaper loads again through
                // the new curve (Settings > Display's contrast).
                Change::Wallpaper(_)
                | Change::DimAtNight(_)
                | Change::Contrast(_)
                | Change::Original(_) => ls.sys.wall = true,
                Change::OwnWallpaper(n) => ls.sys.own = Some(n),
                Change::Desktop(Desktop::Classic) => ls.sys.load_desk = true,
                // The apps' background: the next frame paints the
                // one wanted (its key differs from the one up).
                Change::Desktop(Desktop::Modern)
                | Change::Motion(_)
                | Change::Light(_)
                | Change::BackdropStyle(_)
                | Change::BackdropPerApp(_)
                | Change::BackdropColor(_)
                | Change::BackdropLightness(_)
                | Change::LightLevel(_)
                // The glass: each setting has art records of its
                // own (the renderer keeps their corners by them),
                // and the frost and the backdrops are lit again at
                // a streak change (their keys hold the strength).
                | Change::Glass(_)
                | Change::Tint(_)
                | Change::Streaks(_)
                // Today's cards (R665): the slot draws them next
                // frame; only kept.
                | Change::Today(_)
                // The ring's cards in another order (R1146): the carousel
                // shows them already; only kept.
                | Change::Ring(_)
                // Which sounds the OS makes (R781): the shell's
                // chimes read it; only kept.
                | Change::Sounds(_)
                // When the clock face takes over (R783): the
                // shell's standby reads it; only kept.
                | Change::Power(_)
                // Which program each button opens (R783): the
                // shell's buttons read it; only kept.
                | Change::Buttons(_)
                // How moving lists move (R524): the frame loop
                // reads it each frame; only kept.
                | Change::SlideLists(_)
                // What Start lists: the shell's menu reads it; only kept.
                | Change::StartHidden(_)
                // The on-screen keyboard's size: the shell draws it so
                // from the next time it comes up; only kept.
                | Change::Keys(_)
                // Its other alphabets (R1282): the shell's keyboard reads
                // them; only kept.
                | Change::Alphabets(_) => {}
                // The clock set by hand (Settings > Clock & alarms): as
                // the PC's time over the dock is taken (the frame loop
                // anchors it to the real-time clock and the card).
                Change::ClockSet(m) => {
                    let off = shell.utc_offset();
                    ls.pc_time = Some(((i64::from(m) - i64::from(off)) * 60, off));
                }
                // The sound's level and mute (R781): the shell
                // asked them as the title bar does (taken below
                // with its asks); the image keeps its own level.
                Change::Volume(_) | Change::Mute(_) => {}
            }
            ls.sys.save |= !matches!(c, Change::Volume(_) | Change::Mute(_));
            log_system("changed", &shell.system());
            log_glass(shell);
            pending.get_or_insert(since);
        }
        Action::Game(_) | Action::OldGame(_) => {
            // An old Windows Mobile program from the Games page, or a port.
            let mut number = match *act {
                Action::OldGame(number) => Some(number),
                _ => None,
            };
            let mut named = [0u8; 264];
            // (a test's way in: the runner in a port's file runs the program
            // the card's file names)
            let (mut by_file, mut wants) = ("", 0);
            if rp_kernel_os::OLD_PROGRAMS
                && let Some((path, w)) = old_named(card, &mut named)
            {
                use rp_today::oldfiles::{AS_ON_CF, AS_ON_SD};
                (by_file, wants) = (path, w & !(AS_ON_CF | AS_ON_SD));
                if number.is_none() && wants != w {
                    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
                    let row = rp_today::programs::Row {
                        card: u8::from(w & AS_ON_CF != 0),
                        port: false,
                        dir: dir.as_bytes(),
                        name: name.as_bytes(),
                        copy: 0,
                    };
                    number = Some(row.number());
                }
            }
            let of_page = number.and_then(|n| games::Old::of(n, card, ls.cf));
            let no_game = of_page.as_ref().is_some_and(|o| o.no_game);
            if of_page.is_some() {
                use rp_kernel_gamemode::files::{FPS_AT_LEFT, SHOW_FPS};
                let left = wants & FPS_AT_LEFT;
                let at = shell.old_game_fps(wants & SHOW_FPS != 0);
                wants = wants & !(SHOW_FPS | FPS_AT_LEFT)
                    | match at {
                        _ if no_game => 0,
                        0 => 0,
                        rp_app::system::FPS_LEFT => SHOW_FPS | FPS_AT_LEFT,
                        _ => SHOW_FPS | left,
                    };
                let _ = rp_logln!(RunLog, "game: where its frame rate goes: {at}");
            }
            if number.is_some() {
                let on = of_page
                    .as_ref()
                    .is_some_and(|o| o.card == 0 || ls.cf.is_some());
                if !on || !rp_kernel_os::OLD_PROGRAMS {
                    shell.tell("This game isn't on your cards");
                    pending.get_or_insert(since);
                    return false;
                }
            }
            game_step("begins");
            shell.drop_behind();
            ls.warm.card = None;
            // Game Mode (os-build.md O4b): the game's file read, the
            // card log and the 2700G's queue settled (nothing may
            // write into the shell's RAM once it is frozen: the
            // audio ring only runs inside a chime's call, the card
            // reads only inside this loop), then the kernel's call.
            // It returns when the game has gone, the shell's RAM
            // back byte for byte.
            let games = rp_today::program::GAMES;
            let rp_today::program::GamePort {
                name,
                stem,
                large,
                grants,
                engine,
                ..
            } = games[usize::from(match *act {
                Action::Game(n) => n,
                _ => 0,
            })
            .min(games.len() - 1)];
            // (the runner of old programs has a port's rights, and its own
            // name on the card)
            let (name, stem) = match &of_page {
                None => (name, stem),
                Some(o) => (o.title(), rp_today::program::OLD_STEM),
            };
            // The swap file first.
            // (programs come in from the card through it, R1189: what the
            // last one left would be frozen with the shell; zeros cost
            // the freeze nothing)
            ls.game_file.fill(0);
            if ls.swap_place.is_none() {
                ls.swap_place = open_swap(card, ls.cf, ls.game_file);
            }
            // A recording still running goes on through the game
            // (R570), or, if the hand-over can't be made, is saved
            // before the game takes the machine (R561), the
            // carousel's owed faces read out whole first either way.
            if let Some(rr) = ls.ring3d.as_mut() {
                rec_carousel(
                    &mut *ls.recording,
                    card,
                    rr,
                    gfx,
                    true,
                    true,
                    now_ms,
                    ls.map_scratch,
                );
            }
            if !rec_into_game(&mut *ls.recording, card, now_ms) {
                rec_stop(&mut *ls.recording, card, shell, now_ms);
            }
            game_step("its file read");
            let t0 = rt::ticks();
            // Into the megabytes the kernel keeps for games when
            // it has them (the runner's PE is past the shell's own
            // buffer, os-build.md O4c-7), else into that buffer.
            let read = card.as_mut().and_then(|(c, start)| {
                match rp_kernel_os::with_game_file(|buf| {
                    let n = read_pack(c, *start, stem, buf)?;
                    // (whether it is the one that runs old programs)
                    let old = rp_kernel_os::OLD_PROGRAMS
                        && buf.get(..n).is_some_and(rp_today::oldfiles::is_host);
                    Some((n, old))
                }) {
                    Some(r) => r.map(|(n, old)| (n, true, old)),
                    None => read_pack(c, *start, stem, ls.game_file).map(|n| (n, false, false)),
                }
            });
            match read {
                None => {
                    let _ = rp_logln!(RunLog, "game: {name}: no file on the card");
                    shell.tell(if number.is_some() {
                        "The old games' runner isn't on the card"
                    } else {
                        "This game isn't on the card"
                    });
                }
                Some((len, lent, old)) => {
                    if let Some(net) = ls.net.as_mut() {
                        // (the game is the cards' owner next)
                        net.reset();
                        pccards::stop(net, card, ls.cf, false);
                    }
                    match (*act, &of_page) {
                        (Action::Game(n), _) => {
                            shell.game_starts(n);
                            games::tell_where(n, card);
                            let says = wants & rp_kernel_gamemode::files::SHOW_FPS != 0;
                            games::tell_fps(shell, says, card);
                        }
                        (_, Some(o)) => shell.old_game_starts(o.number),
                        _ => {}
                    }
                    let read_us = rt::ticks().wrapping_sub(t0) / 13 * 4;
                    let _ = rp_logln!(
                        RunLog,
                        "game: {name} read in {read_us} us ({len} bytes); Game Mode in"
                    );
                    game_step("the shell put away");
                    // The warm programs, their frozen pictures and the
                    // picture store's free room given to the game as zero
                    // pages (Game Mode frees those): kit os-0031 kept them
                    // whole and Half-Life ran out loading a map.
                    let dropped = shell.drop_all_warm();
                    // the music's decoders too, unless a song is loaded
                    // (paused): its decoders' set-up (a FLAC's info, an
                    // Ogg's headers) lives in them, and it plays on after
                    // the game (os-slim F5; with none, loaded again when
                    // music next needs them)
                    if !sound::with(|p| p.music.as_ref().is_some_and(|m| m.song.is_some())) {
                        decode::let_go("a game starts");
                    }
                    // R1111: a film shut, its frames, its plane and the
                    // engine's memory back before the 2700G is lent
                    film::let_go(ls, gfx, card, now_ms as u32);
                    let away = rooms::before_game(shell, ls.prog_scratch);
                    // The radar's memory (os-slim R3) the game's too: given
                    // back, not frozen (its rain is packed already and
                    // stayed whole in the freeze).
                    if shell.radar_idle(true) {
                        weather::radar_release(radar, ls, shell, gfx, radar_job, true);
                    }
                    // (a station's logo half made: its room too, R1050)
                    crate::oslogo::forget();
                    ls.globe.to_logo();
                    if let Some(c) = ls.coming.as_deref_mut() {
                        *c = rp_today::program::Coming::none();
                    }
                    ls.prog_scratch.fill(0);
                    // R995: the default pack's packed file (~1.41 MB, its
                    // pictures already compressed: ~390 of the freeze's
                    // 676 whole pages in emu-game, 1.5 MiB the game's heap
                    // went without) dropped for the game. Zero pages cost
                    // the freeze nothing; the loop reads it again from the
                    // card after, in its pieces between frames, as at boot.
                    // (Switcher's R995 also zeroed the radar's two views:
                    // here they are the radar's memory, lent to the kernel
                    // whole just above, so not in the freeze at all.)
                    drop_default_pack(ls, def_file);
                    let _ = rp_logln!(
                        RunLog,
                        "game: the warm programs let go for it ({} of them, bits {dropped:#b}), the open one and the desktop put away (bits {away:#b}), the pictures' free room zeroed, {} pages free",
                        dropped.count_ones(),
                        rp_kernel_os::free_frames().0
                    );
                    // (its list where the game's file would be, free when
                    // the kernel lent the room for that)
                    let (image, files) = if lent {
                        let files = if old {
                            let (on, home) = match &of_page {
                                Some(o) if o.card != 0 => (&mut *ls.cf, Some(&mut *card)),
                                _ => (&mut *card, None),
                            };
                            let path = of_page.as_ref().map_or(by_file, games::Old::path);
                            old_program(
                                on,
                                home,
                                (path, wants),
                                len,
                                ls.game_file,
                                ls.prog_scratch,
                                ((ls.clock_ms + now_ms as i64) / 1000) as u32,
                            )
                        } else {
                            None
                        };
                        (rp_kernel_os::GameImage::Lent(len), files)
                    } else {
                        let file = &ls.game_file[..len];
                        (rp_kernel_os::GameImage::Bytes(file), None)
                    };
                    game_step("the 2700G lent");
                    // The 2700G lent (os-build.md O4c-7): the
                    // display's registers kept, the screen shown
                    // copied into the page layer's scratch (idle in
                    // a game), so the way back shows it at once.
                    while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
                    // Half-Life's runner takes the chip at Windows
                    // Mobile's clock, as its ladder and soaks did (R808).
                    // The old programs' own runs it at the OS's: put down
                    // and up again under a lit picture, the whole screen
                    // shook before each of them (the X51v, 2026-12-30).
                    if CLOCK_TOP && !old {
                        clock_wm(gfx, "for the game");
                    }
                    idle_slow(false);
                    let chip = gfx.lend(cpu.scratch().get_mut(..rp_graphics::SHOWN_WORDS));
                    // The shell's suspend: the 2700G's queue run
                    // dry (its uploads are DMA from the shell's
                    // RAM) and the card log on the card (a game
                    // that hangs the device leaves it).
                    let mut suspend = || {
                        while matches!(gfx.poll(&mut ls.gclock), Step::Wait(_)) {}
                        rp_hal_x51v::cardsink::flush();
                        rt::check_in();
                        true
                    };
                    // Its resume: the shell's other devices were
                    // not the game's; the 2700G is taken back below,
                    // once the kernel has returned.
                    let mut resume = || rt::check_in();
                    // "Half-Life has stopped answering" (R482): over the
                    // frozen picture, answered by D-pad or stylus; Power
                    // held 3 s still closes the game.
                    let asking = core::cell::RefCell::new(super::question::Asking::new());
                    let mut ask = |up: Option<bool>| {
                        let shown = asking.borrow_mut().show(name, up);
                        let _ = rp_logln!(
                            RunLog,
                            "game: {name} {}",
                            match up {
                                Some(_) if !shown => {
                                    "not responding (5 s with no system call); the question NOT shown (the game's picture lies in its place)"
                                }
                                Some(true) => {
                                    "not responding (5 s with no system call): asked, its last save on the card"
                                }
                                Some(false) => {
                                    "not responding (5 s with no system call): asked, no save known to be on the card"
                                }
                                None => "the question taken away",
                            }
                        );
                    };
                    let cal = *cal;
                    let mut answer = || {
                        let a = asking.borrow_mut().answer(&cal);
                        if let Some(wait) = a {
                            let _ = rp_logln!(
                                RunLog,
                                "game: {name}: the answer is {}",
                                if wait { "Wait" } else { "Close game" }
                            );
                        }
                        a
                    };
                    // The unattended game test holds Power for the
                    // player after `AUTO_GAME_END_S`.
                    let auto_t0 = rt::ticks();
                    let mut power = || {
                        gpio.borrow_mut().read(POWER_GPIO)
                            || (AUTO_GAME_S > 0
                                && rt::ticks().wrapping_sub(auto_t0)
                                    // the OS timer wraps at 1,321 s:
                                    // capped so the product can't
                                    > AUTO_GAME_END_S.min(1_300) * 3_250_000)
                    };
                    // (the kernel writes it: never with the lock tab on)
                    let sd_ours = !super::visiting() && !ls.switches.no_writes();
                    let swap = ls.swap_place.filter(|s| s.1 != 0 || sd_ours);
                    let swap = swap.and_then(|(p, cf)| {
                        // (on CF the SD card's identity is unused)
                        let card = match card.as_ref().and_then(|(c, _)| c.sd_identity()) {
                            Some(id) => id,
                            None if cf != 0 => NO_CARD,
                            None => return None,
                        };
                        Some(rp_kernel_os::Swap {
                            lba: p.lba,
                            blocks: p.blocks,
                            card,
                            cf,
                            cf_timing: ls.cf.as_ref().and_then(|(c, _)| c.cf_timing()),
                        })
                    });
                    game_step("the threads parked");
                    // M7b: a playing headset's stream handed to
                    // the game (the runner's sound goes there).
                    // R925: and a connected controller's record after it
                    let mut handed = [0u8; rp_bt::handover::LEN + rp_bt::padover::LEN];
                    // the game has the headset's stream: the song ends
                    sound::with(|p| {
                        ring_drop(p);
                        if let Some(m) = p.music.as_mut() {
                            m.stop("stopped for the game");
                            if m.tick_on.take().is_some()
                                && let Some(dma) = p.dma.as_mut()
                            {
                                rp_hal_api::DmaRing::stop(dma);
                            }
                        }
                    });
                    // (R779 M1b-2) the sound thread parked: the
                    // shell's RAM, its stack too, is frozen next
                    if !sound::park() {
                        let _ = rp_logln!(RunLog, "sound: its thread didn't park before the game");
                    }
                    if !pen::park() {
                        let _ = rp_logln!(RunLog, "pen: its thread didn't park before the game");
                    }
                    if !film::park() {
                        let _ = rp_logln!(RunLog, "films: the thread didn't park before the game");
                    }
                    if !crate::storage::park() {
                        let _ =
                            rp_logln!(RunLog, "storage: its worker didn't park before the game");
                    }
                    if !crate::ostls::park() {
                        let _ = rp_logln!(RunLog, "tls: its worker didn't park before the game");
                    }
                    // TLS's program let go (os-slim F6): its worker is
                    // between passes; a station's connection ends with it
                    // and is made again after the game
                    held::TLS.let_go("a game starts");
                    // R795: the card log's last sector programmed before the
                    // game's own card driver reaches the card
                    if let Some((c, _)) = card.as_mut() {
                        c.settle_sent();
                    }
                    let hs_len = sound::bt(|bt| {
                        bt.map_or(0, |b| {
                            bt_line_held(b);
                            let hs = (&mut handed[..rp_bt::handover::LEN]).try_into();
                            hs.map_or(0, |hs| hs_to_game(b, hs))
                        })
                    });
                    let handed_len = hs_len
                        + sound::bt(|bt| bt.map_or(0, |b| pad_to_game(b, &mut handed[hs_len..])));
                    game_step("the radios handed over");
                    // R950: Wi-Fi off for the whole game (kit de482bca's
                    // game dropped 62% of its headset sound with Wi-Fi
                    // joined, 7% with it off, today-0165), on again after
                    let wifi_back = crate::oswifi::with(|w| {
                        w.as_deref_mut().is_some_and(|w| {
                            w.off_for_game(gpio, super::radios::cpld_of(audio, &mut ls.spare_cpld))
                        })
                    });
                    // R945: the headset's game sound gets the air as the OS's
                    // music to it does (combo mode off, Wi-Fi taking only our
                    // network's frames): the game's frozen OS can't steer it,
                    // and with Wi-Fi joined and sharing, kit de482bca's game
                    // dropped 62% of its sound (today-0165, Wi-Fi off: 7%)
                    if hs_len > 0 {
                        crate::oswifi::with(|w| {
                            if let Some(w) = w.as_deref_mut() {
                                w.bluetooth(false);
                                w.trial_rx(true);
                            }
                        });
                    }
                    game_step("the USB host stopped");
                    // the USB host writes into the shell's RAM, frozen next
                    if USB_HOST {
                        usb_host_stop(&mut ls.usb, shell);
                    }
                    game_step("the kernel's call");
                    // (the game checks in in the loop's place: R796)
                    rt::loop_watch_off();
                    let (outcome, costs) = rp_kernel_os::run_game(&mut rp_kernel_os::Game {
                        image,
                        large,
                        grants,
                        suspend: &mut suspend,
                        resume: &mut resume,
                        ask: &mut ask,
                        answer: &mut answer,
                        power_held: &mut power,
                        swap,
                        files,
                        handed: &mut handed[..handed_len],
                    });
                    sound::bt(|bt| {
                        if let Some(b) = bt {
                            bt_line_back(b);
                            if hs_len > 0 {
                                hs_from_game(b, &handed[..hs_len], now_ms as u32);
                            }
                        }
                    });
                    if USB_HOST {
                        usb_host_again(&mut ls.usb, now_ms as u32);
                    }
                    if wifi_back {
                        crate::oswifi::queue(rp_app::radio::Ask::WifiPower(true));
                    }
                    rooms::after_game(shell, away, ls.prog_scratch);
                    sound::resume();
                    film::resume();
                    crate::storage::resume();
                    crate::ostls::resume();
                    pen::resume();
                    // (M4a) samples from before the game are stale
                    while pen::next().is_some() {}
                    pen::forget_keys();
                    log_game(name, &outcome, &costs);
                    shell.back_from_game();
                    swap_judged(&mut ls.swap_place, &costs);
                    rec_after_game(&mut *ls.recording, now_ms);
                    // The runner powered the codec and its link off as it
                    // ended: the OS's audio taken down on the next pass, so
                    // every sound after a game (a song, a reminder, the
                    // volume's tick) brings it up afresh (os-0038).
                    sound::with(|p| {
                        if let Some(m) = p.music.as_mut() {
                            m.audio_lost = true;
                        }
                    });
                    if AUTO_GAME_S > 0 {
                        ls.auto_back_ms = Some(now_ms + 15_000);
                    }
                    // The card as the kernel started it again after
                    // the game (which may have given it another
                    // address): driven as it is from now on.
                    forget_sectors();
                    if let Some(id) = costs.card {
                        *card = match card.take() {
                            Some((Card::Sd(c), start)) => {
                                Some((Card::Sd(SdCard::adopt(c.into_inner(), id)), start))
                            }
                            other => other,
                        };
                    }
                    if let Some(said) = switches::cf_watch(ls, now_ms, audio, shell, true) {
                        shell.tell(said);
                    }
                    // moved in its slot during the game: it may be another
                    if ls.switches.sd_moved(now_ms, gpio)
                        && let Some((Card::Sd(c), _)) = card.as_mut()
                    {
                        // nor read: the kernel has started whatever is in
                        // there, and it answers
                        c.shut();
                    } else {
                        super::recorder::tape_after_game(ls.recording, card, ls.prog_scratch);
                        if keep_claims(card, "after the game") {
                            put_saves(card, ls.game_file, ls.prog_scratch);
                        }
                    }
                    // Whatever was pressed meanwhile was the game's.
                    let _ = pen_irq.take();
                    ls.switches.after_game(now_ms, gpio);
                    // The brightness's backlight written again.
                    ls.backlight_on = 0;
                    // (before the chip is: the program's last picture is in
                    // its memory still)
                    let ran = !matches!(outcome, rp_kernel_os::Outcome::Refused(_));
                    // (one a test starts by its file is number 0)
                    let number = number.or(old.then_some(0)).filter(|_| ran);
                    let number = number.filter(|_| {
                        let (e, mem) = gfx.two_d().parts();
                        let before = cpu.scratch();
                        let before = before.get(..rp_graphics::SHOWN_WORDS);
                        games::take_scene(&mut e.regs, mem, before, old)
                    });
                    // The 2700G back: the last screen shown at once,
                    // the display's registers put back, every copy
                    // in its memory made again when next needed.
                    let t0 = rt::ticks();
                    chip_mended(gfx.two_d(), "after the game");
                    let px = cpu.scratch();
                    let regs = gfx.take_back(&chip, px.get(..rp_graphics::SHOWN_WORDS));
                    px.fill(0);
                    // the OS's clock again (the game's runner put Windows
                    // Mobile's back as it ended)
                    // (an old program's leaves it as it was: no second step)
                    if CLOCK_TOP && !(old && clock_is_top(gfx)) {
                        clock_top(gfx, "after the game");
                    }
                    idle_slow(true);
                    rp_today::load_wallpaper(gfx.two_d(), ls.wallpaper, Depth::Rgb565, ls.wall);
                    shell.set_wall(ls.wall.found());
                    gfx.two_d().wallpaper_changed();
                    ls.wall_id += 1;
                    gfx.two_d().wallpaper_is(ls.wall_id);
                    // The pages' pictures: made again (lent, as to
                    // the radar), the one on the layer in place.
                    if let Some(pc) = pc {
                        let _ = super::draw::part_made_lent(gfx, pc, ls);
                    }
                    for i in 0..3 {
                        if ls.shown_tab == Some(i as u8) {
                            ls.page_light[i] = None;
                        } else if let (Some(pc), Some((h, _))) = (pc, pages[i].take()) {
                            let _ = gfx.free_picture(pc, h);
                            ls.pages_lent |= 1 << i;
                        }
                    }
                    ls.pages_check = true;
                    ls.window_key = None;
                    ls.ahead_for = None;
                    if ls.band_pool.total() > 0 || radar_job.is_some() {
                        ls.banded = None;
                        *radar_job = None;
                        if let Some(m) = radar.as_mut() {
                            for f in 0..rp_weather::radar::PAST {
                                m.store.set_composed(f, None);
                            }
                        }
                        shell.set_radar_ready(0);
                        for h in ls.band_pool.take_pics().into_iter().flatten() {
                            let _ = gfx.free_picture(ls.rc, h);
                        }
                    }
                    shell.chip_memory_lost();
                    let _ = rp_logln!(
                        RunLog,
                        "game: the 2700G back: {regs} display registers put back, the last screen shown, its copies made again from RAM in {} us",
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                    if let Some(number) = number {
                        games::keep_scene(number, costs.held, card);
                    }
                    shell.game_ended();
                    if let rp_kernel_os::Outcome::Refused(_) = outcome {
                        shell.tell(if no_game {
                            "This program didn't start"
                        } else {
                            "This game didn't start"
                        });
                    }
                    // (a port without its engine ended at once and nothing
                    // was said, 2026-12-30)
                    let short = !old
                        && matches!(outcome, rp_kernel_os::Outcome::Ended(r) if r[0] != 0)
                        && card
                            .as_mut()
                            .is_some_and(|(c, start)| !rp_today::rec::taken(c, *start, engine));
                    // (5 s of the OS timer: nobody quits a game so soon)
                    let at_once = costs.game_ticks < 5 * 3_250_000;
                    if short {
                        shell.tell("This game's engine isn't on the card");
                    } else if (number.is_some() || !old)
                        && let Some(said) = match outcome {
                            rp_kernel_os::Outcome::Ended(r) => {
                                rp_today::oldfiles::why(r[0], no_game, at_once)
                            }
                            rp_kernel_os::Outcome::Fault { .. } => {
                                rp_today::oldfiles::why(0xDEAD_0001, no_game, at_once)
                            }
                            _ => None,
                        }
                    {
                        shell.tell(said);
                    }
                }
            }
            // The game's result on the card at once (refused or
            // run: the line a person asks about first).
            rp_hal_x51v::cardsink::flush();
            pending.get_or_insert(since);
        }
        Action::Nothing => {}
    }
    false
}

/// R995: the default pack out of RAM for a game, its load started afresh
/// (`pack_file_pass` reads it again in pieces once the shell is back).
/// Rule 0: Dell's and the textbook way keep a resident cache through a
/// suspend; ours drops what the card already holds, so the freeze keeps
/// no copy of it and the game's heap no longer swings with it.
fn drop_default_pack(ls: &mut Loop<'static>, def_file: &mut [u8]) {
    if !ls.def_on_card || ls.def_index.is_none() {
        return;
    }
    def_file.fill(0);
    ls.tail.forget();
    ls.def_index = None;
    ls.def_load = None;
    ls.def_failed = false;
    ls.def_on_card = false;
}
