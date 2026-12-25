//! The Music app's input, whoever hosts it (R787c step 6): the ring while
//! its Music page shows the app, and the Music program always. One copy,
//! generic over the host's targets ([`Host`]), so the two never drift.

use super::music_app::{HOLD_MS, Host, SCRUB_MS, Target, View, confirm_key, volume_at};
use super::{Answer, Event, Key, MUSIC, Place, Reply, Text, Want};
use rp_app::Ctx;

/// A stroke under way: where the pen went down, and whether it has gone
/// sideways (a swipe, not a scroll).
#[derive(Clone, Copy)]
pub struct Stroke {
    pub x: u16,
    pub y: u16,
    pub across: bool,
}

/// How far the pen goes sideways to turn (a tab, or the ring's page).
pub const SWIPE: u16 = 80;

impl<H: Host> View<'_, H> {
    /// The target under the pen: the frame's, then the
    /// page's content.
    pub fn hit(&self, x: u16, y: u16) -> Option<H> {
        if let Some(h) = self.s.dots.at(x, y) {
            return Some(h);
        }
        let (x, cy) = self.s.content(x, y)?;
        self.s.spots.at(x, cy)
    }

    /// R884: a tap [`Self::hit`] found nothing under: the nearest target
    /// within the slop, asked only where nothing else takes the tap.
    pub fn near_hit(&self, x: u16, y: u16) -> Option<H> {
        // (under the last whole row: the more-below key's, or air)
        if self.s.list.under(y) {
            return None;
        }
        let (x, cy) = self.s.content(x, y)?;
        self.s.spots.near(x, cy)
    }

    /// The target a tap takes: [`Self::hit`], else [`Self::near_hit`].
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn pick(&self, x: u16, y: u16) -> Option<H> {
        self.hit(x, y).or_else(|| self.near_hit(x, y))
    }

    /// The text the app is taking first (R763): a delete being confirmed,
    /// a station's address or a playlist's name being typed. `None`: none.
    pub fn text_event(&mut self, e: Event) -> Option<Reply> {
        if let Some(s) = self.m.confirm_del {
            let yes = match e {
                Event::Key(Key::SoftRight) => Some(true),
                Event::Key(Key::SoftLeft | Key::App) => Some(false),
                Event::PenUp { x, y } => [true, false]
                    .into_iter()
                    .find(|&y2| confirm_key(y2).contains_point(x, y)),
                _ => None,
            };
            return Some(match yes {
                Some(y) => {
                    self.m.confirm_del = None;
                    if y {
                        self.m.deleting = Some(s);
                    }
                    Reply::Redraw
                }
                None => Reply::Nothing,
            });
        }
        if self.m.typing_url {
            // anything else on the page touched, or an arrow: the keyboard
            // goes, the address stays, and the page has the event (the
            // three dots and the kept stations did nothing while it was up)
            if matches!(
                e,
                Event::PenDown { .. }
                    | Event::Key(Key::Up | Key::Down | Key::Left | Key::Right | Key::SoftRight)
            ) {
                self.m.typing_url = false;
                return None;
            }
            return Some(match e {
                // (a search's words may have spaces; an address none)
                Event::Char(c) if c.is_ascii_graphic() || (c == b' ' && !self.m.address) => {
                    let line = self.m.line();
                    let mut t = [0u8; 200];
                    let n = line.get().len();
                    if n < t.len() {
                        t[..n].copy_from_slice(line.get());
                        t[n] = c;
                        *line = Text::of(&t[..=n]);
                    }
                    Reply::Redraw
                }
                Event::Delete => {
                    let line = self.m.line();
                    let n = line.get().len().saturating_sub(1);
                    let mut t = [0u8; 200];
                    t[..n].copy_from_slice(&line.get()[..n]);
                    *line = Text::of(&t[..n]);
                    Reply::Redraw
                }
                Event::Done => {
                    self.m.typing_url = false;
                    // R1025 (the owner: "url needs to be its own radio
                    // button and then serach ... by name"): the URL key's
                    // line plays (Open URL's way); the looking glass's is a
                    // search by name, its stations, genres and places on
                    // the dial, never played
                    let u = self.m.find.get();
                    if self.m.address {
                        self.play_url();
                    } else if !u.is_empty()
                        && let Some(c) = self.cloud.as_deref_mut()
                    {
                        c.find = Text::of(u);
                        c.dial(crate::cloud::List::Stations, 0, b"");
                        self.m.tune.set(crate::tuner::Band::Found, 0);
                    }
                    Reply::Animate
                }
                Event::Key(Key::SoftLeft) => {
                    self.m.typing_url = false;
                    Reply::Redraw
                }
                _ => Reply::Nothing,
            });
        }
        if self.m.naming {
            return Some(match e {
                Event::Char(c) if self.m.pl_name_n < self.m.pl_name.len() => {
                    // only what a card's name may hold
                    if c.is_ascii_alphanumeric() || matches!(c, b' ' | b'-' | b'_') {
                        self.m.pl_name[self.m.pl_name_n] = c;
                        self.m.pl_name_n += 1;
                    }
                    Reply::Redraw
                }
                Event::Delete => {
                    self.m.pl_name_n = self.m.pl_name_n.saturating_sub(1);
                    Reply::Redraw
                }
                Event::Done => {
                    self.m.naming = false;
                    if self.m.pl_name_n > 0 && self.m.qlen > 0 {
                        self.m.pls_save = true;
                    }
                    Reply::Redraw
                }
                Event::Key(Key::SoftLeft) => {
                    self.m.naming = false;
                    Reply::Redraw
                }
                _ => Reply::Nothing,
            });
        }
        None
    }

    /// The search being typed (R763); `None` leaves the event on.
    pub fn search_event(&mut self, e: Event) -> Option<Reply> {
        // only while its keys are the ones shown (as `keyboard`): a search
        // left standing behind Spotify's took Spotify's DONE (kit os-0041,
        // "they keyboard close button isnt working")
        if !self.m.searching || self.m.app() != Some(crate::Tab::Songs) || self.m.detail.is_some() {
            return None;
        }
        match e {
            Event::Char(c) if self.m.query_n < self.m.query.len() => {
                self.m.query[self.m.query_n] = c;
                self.m.query_n += 1;
                self.s.list.top();
                Some(Reply::Redraw)
            }
            Event::Delete => {
                self.m.query_n = self.m.query_n.saturating_sub(1);
                self.s.list.top();
                Some(Reply::Redraw)
            }
            Event::Done => {
                self.m.searching = false;
                Some(Reply::Redraw)
            }
            _ => None,
        }
    }

    /// A key of the player, the word for the OS's player. Back and next
    /// stay inside the card's list.
    pub fn play(&mut self, t: Target) -> Reply {
        // R1013: a station on the deck: Play or Pause holds it, Back and
        // Next the saved stations either side of it
        if self.m.playing.is_none() && self.m.station.is_some() {
            match t {
                Target::Player(1) => self.m.want = Some(Want::Pause),
                Target::Player(k) => self.saved_step(k == 2),
                _ => {}
            }
            return Reply::Animate;
        }
        // R1030: a station the last played: Play tunes it again, Back and
        // Next the saved stations either side of it
        if self.m.playing.is_none() && self.m.cued_station {
            self.m.cued_station = false;
            match t {
                Target::Player(1) => {
                    let now = self.m.tune.now;
                    self.m.tune.band = crate::tuner::Band::Saved;
                    self.m.tune.pick = self.m.tune.tuned;
                    self.m.tune.go(crate::tuner::Step::Page, now);
                }
                Target::Player(k) => self.saved_step(k == 2),
                _ => {}
            }
            return Reply::Animate;
        }
        let songs = self.files[0].n;
        let now = self.m.playing;
        self.m.want = match (t, now) {
            (Target::Player(1), Some(_)) => Some(Want::Pause),
            // stopped: the last song from where it was left (R763)
            (Target::Player(1), None) if self.resume_ok().is_some() => {
                let (n, part) = self.resume_ok().unwrap_or((0, 0));
                self.m.resume_seek = Some((n, part));
                Some(Want::Song(n))
            }
            (Target::Player(1), None) if songs > 0 => Some(Want::Song(0)),
            // Back, as every modern player has it (R755, the owner: the
            // buttons "very broken"): past 3 s the song again from its
            // start, else the one before; the first song starts over.
            // (R756: the OS's queue decides which: the app's list, shuffled
            // or not, repeat as set)
            (Target::Player(0), Some(_)) => Some(Want::Back),
            (Target::Player(2), Some(_)) => Some(Want::Next),
            // Stopped: Back plays the first song (the one shown cued),
            // Next the one after it.
            (Target::Player(0), None) if songs > 0 => Some(Want::Song(0)),
            (Target::Player(2), None) if songs > 0 => Some(Want::Song(1.min(songs - 1))),
            _ => None,
        };
        Reply::Redraw
    }

    /// The app's target acted on: the player's keys, else the app's own.
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn act(&mut self, h: H) -> Reply {
        match h.music() {
            Some(t @ Target::Player(_)) => self.play(t),
            _ => self.app_act(h).unwrap_or(Reply::Nothing),
        }
    }

    /// The app's keys (R756): the softkeys Back and the app's other half,
    /// the D-pad through its targets, its left and right the needle (the
    /// seek bar focused) or a letter (Songs), else past the last target
    /// the tab beside.
    // per event, not per frame: built small (R1014 made room, ADR-0005)
    #[optimize(size)]
    pub fn app_key(&mut self, k: Key, ms: u32) -> Reply {
        self.m.tune.now = ms;
        // R1014: the tuner's dial turns a station a press
        if self.m.detail == Some(crate::music_app::Detail::Radio)
            && matches!(k, Key::Left | Key::Right)
            && self.tune_turn(if k == Key::Right { 1 } else { -1 }, ms)
        {
            return Reply::Animate;
        }
        if let Some(r) = self.sorts_key(k) {
            return r;
        }
        match k {
            // its own program's Now Playing: back to the Music page, as
            // an app closes (R763)
            Key::SoftLeft
                if self.m.alone()
                    && self.m.detail.is_none()
                    && self.m.app() == Some(super::Tab::Now) =>
            {
                Reply::Open(Place::PageBack(MUSIC))
            }
            Key::SoftLeft => {
                self.app_back();
                Reply::Redraw
            }
            // R867: the main action, play or pause (the menu is the ⋯)
            // (R1060: a station playing is paused as the bar's key does)
            Key::SoftRight
                if self.m.playing.is_none() && self.m.station.is_some_and(|s| s.phase == b'p') =>
            {
                self.act(H::of(super::Target::Radio(0)))
            }
            Key::SoftRight => self.act(H::of(super::Target::Player(1))),
            Key::Enter => {
                let facing = self.facing().filter(|_| self.flowing());
                let h = facing.map(|al| H::of(Target::Album(al)));
                self.s.fsel.or(h).map_or(Reply::Nothing, |h| self.act(h))
            }
            k if let Some(moved) = self.frame_key(k) => {
                if moved {
                    Reply::Redraw
                } else {
                    Reply::Nothing
                }
            }
            Key::Left | Key::Right if self.app_side_key(k == Key::Right, ms) => {
                // (the letters an arrow brought up go by the ticks)
                if self.letters_linger() {
                    Reply::Animate
                } else {
                    Reply::Redraw
                }
            }
            // On the three-dot key (in the band, not the page's content):
            // nothing above it; any other arrow back to the page's top
            Key::Up if self.s.fsel == Some(H::MENU) => Reply::Nothing,
            Key::Down | Key::Left | Key::Right if self.s.fsel == Some(H::MENU) => {
                self.s.fsel = None;
                if self.focus_keys() || self.s.step_focus(Key::Down) {
                    Reply::Redraw
                } else {
                    Reply::Nothing
                }
            }
            Key::Up | Key::Down | Key::Left | Key::Right => {
                if self.s.step_focus(k) {
                    return Reply::Redraw;
                }
                match k {
                    // Past the top: the three-dot key (full-screen-apps.md
                    // F8; R775's conformance check found it out of the
                    // D-pad's reach: it is a band target, not the page's)
                    Key::Up if self.focus_head() => Reply::Redraw,
                    // past the end: the dock, or the foot tabs (R813)
                    Key::Down if self.focus_foot() => Reply::Redraw,
                    Key::Left if self.app_turn(-1) => Reply::Redraw,
                    Key::Right if self.app_turn(1) => Reply::Redraw,
                    _ => Reply::Nothing,
                }
            }
            // R882: Music's own program button (Settings > Buttons):
            // Now Playing at once from anywhere in it, as Windows Mobile's
            // own button goes to an app's main view (today-0179: ten
            // presses answered with nothing)
            Key::App => {
                self.app_tab(super::Tab::Now);
                self.s.list.top();
                self.s.fsel = None;
                Reply::Redraw
            }
        }
    }

    /// The pen on Albums' stage (R813): the row follows a drag, a flick
    /// carries it, a tap brings a sleeve or opens the one facing; its own
    /// motion a step a tick. `None`: not the stage's.
    fn flow_pen(&mut self, e: Event, ms: u32) -> Option<Reply> {
        let n = self.m.lib.na;
        let was = self.facing();
        let r = match e {
            Event::PenDown { x, y } if super::flow::STAGE.contains_point(x, y) => {
                self.m.flow.down(x, ms);
                self.s.fsel = None;
                Some(Reply::Redraw)
            }
            Event::PenMove { x, .. } if self.m.flow.holds() => {
                Some(if self.m.flow.drag(x, n, ms) {
                    Reply::Animate
                } else {
                    Reply::Nothing
                })
            }
            Event::PenUp { x, y } if self.m.flow.holds() => Some(if self.m.flow.up(n, ms) {
                match self.stage_tap(x, y, ms) {
                    Some(al) => self.act(H::of(Target::Album(al))),
                    None => Reply::Animate,
                }
            } else {
                Reply::Animate
            }),
            Event::Tick if self.m.flow.step(ms) => {
                let _ = self.s.list.event(e, self.s.view, ms);
                Some(Reply::Animate)
            }
            _ => None,
        };
        // another album faces: its songs from their first
        if r.is_some() && self.facing() != was && self.m.detail.is_none() {
            self.s.list.top();
            self.s.fsel = None;
        }
        r
    }

    /// The pen in the app (R756, R763, R764): the needle and the volume
    /// follow it, a row held opens its menu, Back
    /// or Next held scrubs, a swipe turns the tab, a tap acts where it went
    /// down and came up.
    pub fn app_pen(&mut self, e: Event, cx: &Ctx, stroke: &mut Option<Stroke>) -> Reply {
        let ms = cx.ms;
        self.m.tune.now = ms;
        let view = self.s.view;
        if self.flowing()
            && let Some(r) = self.flow_pen(e, ms)
        {
            return r;
        }
        if let Some(r) = self.songs_pen(e, ms) {
            return r;
        }
        match e {
            Event::PenDown { x, y } => {
                *stroke = Some(Stroke {
                    x,
                    y,
                    across: false,
                });
                self.s.down = self.pick(x, y);
                match self.s.down.and_then(H::music) {
                    Some(Target::Seek) if self.m.playing.is_some() => {
                        self.m.seeking = true;
                        self.m.want = Some(Want::Seek(self.seek_part(x)));
                        return Reply::Redraw;
                    }
                    Some(Target::Volume) => {
                        self.m.voluming = true;
                        self.set_volume(volume_at(x));
                        return Reply::Redraw;
                    }
                    // R1014: the dial held, to turn
                    Some(Target::Dial) => {
                        self.m.tune.grab = Some((x, self.m.tune.needle));
                        // R1047: a finger on a spinning dial catches it
                        self.m.tune.spin = None;
                        (self.m.tune.pen, self.m.tune.vel) = ((x, ms), 0);
                        return Reply::Redraw;
                    }
                    _ => {}
                }
                let _ = self.s.list.event(e, view, ms);
                let held = match self.s.down.and_then(H::music) {
                    Some(Target::Song(_) | Target::Queue(_)) => self.m.alone(),
                    Some(Target::Cloud(i)) => self.m.alone() && self.cloud_hold(i),
                    Some(Target::Player(0 | 2)) => self.m.playing.is_some(),
                    _ => false,
                };
                if held {
                    // the hold timed by the ticks (R763)
                    self.m.held_at = Some(ms);
                    return Reply::Animate;
                }
                Reply::Redraw
            }
            Event::PenMove { x, y } => {
                if let Some((gx, from)) = self.m.tune.grab {
                    self.m.tune.pen_moved(x, ms);
                    // (the scale follows the pen: drawn left, the stations
                    // to the right come under the needle)
                    let to = i64::from(from)
                        + (i64::from(gx) - i64::from(x)) / i64::from(crate::tuner::TICK);
                    let by = (to - i64::from(self.m.tune.needle)) as i32;
                    return if by != 0 && self.tune_turn(by, ms) {
                        Reply::Redraw
                    } else {
                        Reply::Nothing
                    };
                }
                if self.m.seeking {
                    self.m.want = Some(Want::Seek(self.seek_part(x)));
                    return Reply::Redraw;
                }
                if self.m.voluming {
                    self.set_volume(volume_at(x));
                    return Reply::Redraw;
                }
                if let Some(s) = stroke.as_mut()
                    && !s.across
                    && x.abs_diff(s.x) > rp_app::scroll::DRAG_PX
                    && x.abs_diff(s.x) > y.abs_diff(s.y)
                {
                    s.across = true;
                    self.s.down = None;
                }
                if stroke.is_some_and(|s| s.across) {
                    return Reply::Nothing;
                }
                match self.s.list.event(e, view, ms) {
                    Answer::Moved => {
                        self.s.down = None;
                        Reply::Animate
                    }
                    _ => Reply::Nothing,
                }
            }
            Event::PenUp { x, y } => {
                if let Some((gx, from)) = self.m.tune.grab.take() {
                    *stroke = None;
                    self.s.down = None;
                    // R1047: a flick spins on, slowed by friction (the
                    // dial's frames turn it: `Event::Tick`)
                    if self.m.tune.needle != from && self.m.tune.release(ms) {
                        return Reply::Animate;
                    }
                    // R1033 (the owner: the dial "does nothing when clicked
                    // on"): a tap, not a turn, tunes the tick tapped, as a
                    // finger set on a radio's scale does; on the needle, it
                    // tunes at once
                    if !self.dial_holds() && self.m.tune.needle == from {
                        // R1033: an empty dial tapped (not turned) asks for
                        // its stations again
                        self.show_band(self.m.tune.band, 0);
                    }
                    if self.m.tune.needle == from && x.abs_diff(gx) < crate::tuner::TICK {
                        let mid = 8 + crate::dial_art::DIAL_W / 2;
                        let by = (i32::from(x) - i32::from(mid)) / i32::from(crate::tuner::TICK);
                        if self.tune_turn(by, ms) || by == 0 && self.dial_holds() {
                            self.m.tune.turned = Some(ms.wrapping_sub(crate::tuner::SETTLE_MS));
                        }
                    }
                    return Reply::Animate;
                }
                if core::mem::take(&mut self.m.voluming) {
                    *stroke = None;
                    self.s.down = None;
                    self.set_volume(volume_at(x));
                    return Reply::Redraw;
                }
                if core::mem::take(&mut self.m.seeking) {
                    *stroke = None;
                    self.s.down = None;
                    self.m.want = Some(Want::Seek(self.seek_part(x)));
                    return Reply::Redraw;
                }
                self.m.held_at = None;
                if self.m.scrub.take().is_some() {
                    // the scrub ends where it is: no Back or Next
                    *stroke = None;
                    self.s.down = None;
                    self.m.asked_player = false;
                    return Reply::Redraw;
                }
                let s = stroke.take();
                let a = self.s.list.event(e, view, ms);
                let down = self.s.down.take();
                if let Some(s) = s
                    && s.across
                {
                    if x.abs_diff(s.x) >= SWIPE {
                        // the tab beside
                        self.app_turn(if x < s.x { 1 } else { -1 });
                    }
                    return Reply::Redraw;
                }
                match a {
                    Answer::Moved => Reply::Animate,
                    _ => match (down, self.pick(x, y)) {
                        // Acts where the touch went down and came up.
                        (Some(d), Some(u)) if d == u => self.act(d),
                        _ => Reply::Redraw,
                    },
                }
            }
            Event::Tick => {
                // R1047: the dial spinning on after a flick, a station a
                // tick at a time, stopped at its ends
                if self.m.tune.spin.is_some() {
                    let (by, on) = self.m.tune.spin_step(ms);
                    if by != 0 && !self.tune_turn(by, ms) {
                        self.m.tune.spin = None;
                    }
                    return if on || by != 0 {
                        Reply::Animate
                    } else {
                        Reply::Redraw
                    };
                }
                // Back or Next held: the needle scrubs (R763)
                if let Some((ahead, last, steps)) = self.m.scrub {
                    if ms.wrapping_sub(last) >= SCRUB_MS {
                        self.m.scrub = Some((ahead, ms, steps.saturating_add(1)));
                        self.scrub_step(ahead, steps);
                    }
                    return Reply::Animate;
                }
                if let Some(t) = self.m.held_at {
                    match self.s.down.and_then(H::music) {
                        Some(Target::Player(p @ (0 | 2))) => {
                            if ms.wrapping_sub(t) >= HOLD_MS {
                                self.m.held_at = None;
                                self.s.down = None;
                                self.m.scrub = Some((p == 2, ms, 1));
                                self.scrub_step(p == 2, 0);
                            }
                            return Reply::Animate;
                        }
                        // a row held long enough: its menu (R763)
                        Some(Target::Song(_) | Target::Queue(_) | Target::Cloud(_)) => {
                            if ms.wrapping_sub(t) < HOLD_MS {
                                return Reply::Animate;
                            }
                            self.m.held_at = None;
                            self.m.mtarget = self.s.down.take().and_then(H::music);
                            *stroke = None;
                            self.m.held_open = true;
                            self.m.menu.open();
                            return Reply::Redraw;
                        }
                        _ => self.m.held_at = None,
                    }
                }
                match self.s.list.event(e, view, ms) {
                    Answer::Moved => Reply::Animate,
                    _ if self.letters_linger() => Reply::Animate,
                    _ => Reply::Nothing,
                }
            }
            _ => Reply::Nothing,
        }
    }
}
