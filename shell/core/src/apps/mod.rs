//! The organiser's part of the shell (docs/design/pim-store.md): the one
//! store the app programs share, today's date, and the notification
//! service: the reminder banner over any screen, its sound and snooze, for
//! Calendar and Tasks alike (docs/design/notifications.md).
//!
//! The apps themselves are their own programs since 2026-11-14 (the
//! verdict on batch 1; `apps/*`, rp-app): version 1's views, built into
//! the shell, are gone. A reminder never needs its app loaded.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile kept each app's records
//! in its own database and had each app register its alarms with the
//! kernel's notification database (a second copy of the time, stale after
//! a sync); iOS and Android do the same (`UNUserNotificationCenter`,
//! `AlarmManager`, registered again after a reboot). Ours keeps one store
//! and reads the alerts from it ([`rp_pim::remind`]): nothing registered,
//! nothing to forget, and a record changed by a sync reminds at its new
//! time. The next alert is worked out once per change of the records, so a
//! minute's tick is one comparison, and [`Shell::next_reminder`] is the one
//! minute the device must be awake for.

use rp_draw::{Cmd, Frame, Rect};
use rp_pim::date::{self, DAY_MIN, Date};
use rp_pim::remind;
use rp_pim::store::{Kind, Rec, Store, tag};
use rp_weather::Line;

use super::{Action, DIM, FOCUS, H, Shell, TEXT, W, panel};

/// The memory the organiser is given ([`Shell::give_apps`]): the store's.
pub const MEMORY: usize = rp_pim::store::MEMORY;

/// The snoozes the banner offers, in minutes (calendar-rule0.md: "Snooze
/// 5 / 15 min").
pub const SNOOZE_MIN: [u32; 2] = [5, 15];
/// Reminders waiting at once.
const DUE_MAX: usize = 4;
/// How far ahead the next alert is looked for; with none in it, the look
/// is made again then (a repeating appointment's far occurrences).
const PLAN_AHEAD: u32 = 7 * DAY_MIN;
/// An alert missed by a change of the records (one made with its alert
/// already past) still comes up within this many minutes.
const LATE_MIN: u32 = 60;

/// The banner: a glass card under the title bar, what and when over a row
/// of four keys (5 MIN, 15 MIN, DISMISS, OPEN). The pick, look A of three
/// (2026-11-23, R373: docs/design/notifications.md).
#[derive(Clone, Copy)]
struct Layout {
    card: Rect,
    keys: [Rect; 4],
}

const CARD_H: u16 = 124;
const KEY_Y: u16 = 40 + CARD_H - 8 - 34;
const LAYOUT: Layout = Layout {
    card: Rect::new(8, 40, W - 16, CARD_H),
    keys: [
        Rect::new(16, KEY_Y, 106, 34),
        Rect::new(16 + 114, KEY_Y, 106, 34),
        Rect::new(16 + 2 * 114, KEY_Y, 106, 34),
        Rect::new(16 + 3 * 114, KEY_Y, 106, 34),
    ],
};

/// An alarm (R411, docs/design/notifications.md "Alarms"): its tone again
/// every this many ms, starting this soft (percent of the sound's level)
/// and reaching full over [`RISE_MS`]; unanswered after [`MISSED_MS`] it
/// stops and says it was missed.
const RING_EVERY_MS: u32 = 2_500;
const RISE_FROM: u32 = 20;
/// How long after the D-pad's middle counts as held (450 ms) it stops an
/// alarm over the lock: a second in all.
const STOP_HOLD_MS: u32 = 550;
const RISE_MS: u32 = 30_000;
const MISSED_MS: u32 = 5 * 60_000;
/// An alarm's snoozes, minutes (the pick, `r411-alarm-ringing`).
pub const ALARM_SNOOZE_MIN: [u32; 3] = [5, 10, 15];
/// A birthday's reminder, minutes after midnight (9:00 AM).
const BIRTHDAY_AT: u32 = 9 * 60;

/// The ringing card (`r411-alarm-ringing`): the time large, what it is
/// for, STOP wide, and the three snoozes under it.
const ALARM: Layout = Layout {
    card: Rect::new(16, 120, W - 32, 360),
    keys: [
        Rect::new(32, 358, W - 64, 54),
        Rect::new(32, 424, 132, 40),
        Rect::new(32 + 142, 424, 132, 40),
        Rect::new(32 + 284, 424, 132, 40),
    ],
};

/// A sound for the image to play ([`Shell::take_chime`]): which of
/// `rp_audio::chime::TONES`, and how loud (percent of the chime's level).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sound {
    /// The tone, 0-5.
    pub tone: u8,
    /// Percent of the level, 1-100.
    pub level: u8,
}

/// An alarm ringing (or rung out unanswered) for the banner's first alert.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Ringing {
    id: u32,
    at: u32,
    tone: u8,
    since: u32,
    last: u32,
    missed: bool,
}

/// The previews' and tests' names for the banner's keys.
pub mod preview {
    use super::LAYOUT;
    /// The banner's Snooze 5 min.
    pub const REMINDER_SNOOZE: rp_draw::Rect = LAYOUT.keys[0];
    /// The banner's Snooze 15 min.
    pub const REMINDER_SNOOZE_15: rp_draw::Rect = LAYOUT.keys[1];
    /// The banner's Dismiss.
    pub const REMINDER_DISMISS: rp_draw::Rect = LAYOUT.keys[2];
    /// The banner's Open.
    pub const REMINDER_OPEN: rp_draw::Rect = LAYOUT.keys[3];
    /// The banner's card.
    pub const REMINDER_CARD: rp_draw::Rect = LAYOUT.card;
}

/// An alert waiting on the banner: the record, when it sounded and the
/// start of the occurrence it is for.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Due {
    id: u32,
    at: u32,
    start: u32,
    /// A plain reminder that came due on an empty battery: never sounded,
    /// said as missed.
    missed: bool,
}

const NO_DUE: Due = Due {
    id: 0,
    at: 0,
    start: 0,
    missed: false,
};

/// The minute the battery ran out, kept with the records while it is owed
/// ([`Shell::empty_began`]).
const EMPTY_NAME: &[u8] = b"Empty battery";

/// The organiser's state (small: the records are in the memory given).
pub(crate) struct Apps {
    /// The year, when the caller has said ([`Shell::set_year`]).
    pub(crate) year: Option<u16>,
    /// Alerts waiting (one per record: a later alert of the same record
    /// takes its place), the minute last checked, the next one due, and
    /// the store's change count it was worked out at.
    due: [Due; DUE_MAX],
    pub(crate) n_due: u8,
    checked: Option<u32>,
    next_due: Option<u32>,
    planned: Option<u32>,
    /// The last alerts answered (record, minute): a change of the records
    /// does not bring them back.
    gone: [(u32, u32); 4],
    /// Snoozed alerts and the minute each comes back.
    snoozed: [(Due, u32); DUE_MAX],
    n_snoozed: u8,
    /// The battery ran out at this minute, and the reminders due since are
    /// not all shown yet.
    pub(crate) owed: Option<u32>,
    /// It came from the card, from a run before this one: the next look goes
    /// back to it, once.
    look_back: bool,
    /// An alert has just come up (or come back from a snooze), or an
    /// alarm's next ring is due: the image sounds it once
    /// ([`Shell::take_chime`]).
    chime: Option<Sound>,
    /// What the open program asked of the radios, oldest first, for the
    /// OS's radio service ([`Shell::take_radio_ask`], R667).
    pub(crate) radio: [Option<rp_app::radio::Ask>; 4],
    /// The banner's first alert ringing as an alarm (R411).
    ringing: Option<Ringing>,
    /// An alert's sound has just come up: worked out by the shell (it
    /// needs the record and the apps' settings).
    sound_due: bool,
    /// The banner's key under the pen (0-3), and whether the pen went
    /// down on the banner (its lift is the banner's, wherever it is).
    press: Option<u8>,
    down_on_banner: bool,
    /// The D-pad's middle held on an alarm over the lock: when it stops it.
    stop_at: Option<u32>,
    /// The program's last pen-down changed what it drew (a press shown):
    /// its lift is drawn whatever the program answers (R688).
    pub(crate) down_drew: bool,
}

impl Apps {
    pub(crate) const fn new() -> Self {
        Self {
            year: None,
            due: [NO_DUE; DUE_MAX],
            n_due: 0,
            checked: None,
            next_due: None,
            planned: None,
            gone: [(0, 0); 4],
            snoozed: [(NO_DUE, 0); DUE_MAX],
            n_snoozed: 0,
            owed: None,
            look_back: false,
            chime: None,
            radio: [None; 4],
            ringing: None,
            sound_due: false,
            press: None,
            down_on_banner: false,
            stop_at: None,
            down_drew: false,
        }
    }

    /// `d` onto the banner: in place of an earlier alert of its record (a
    /// snoozed one of it dropped), else at the end if there is room.
    /// Whether it is new to the banner.
    fn show(&mut self, d: Due) -> bool {
        let n = usize::from(self.n_snoozed);
        if let Some(k) = self.snoozed[..n].iter().position(|s| s.0.id == d.id) {
            self.snoozed[k] = self.snoozed[n - 1];
            self.n_snoozed -= 1;
        }
        let n = usize::from(self.n_due);
        if let Some(k) = self.due[..n].iter().position(|x| x.id == d.id) {
            let fresh = self.due[k].at < d.at;
            if fresh {
                self.due[k] = d;
            }
            return fresh;
        }
        if n < DUE_MAX {
            self.due[n] = d;
            self.n_due += 1;
            return true;
        }
        false
    }
}

/// A record's colour: its calendar's or its list's (the kit's identity
/// colours), or the tint.
fn colour_of(s: &Store<'_>, r: &Rec<'_>) -> rp_draw::Argb {
    let owner = if r.kind == Kind::Task {
        r.num(tag::LIST)
    } else {
        r.num(tag::CAL)
    };
    owner
        .and_then(|id| s.get(id))
        .and_then(|o| o.num(tag::COLOUR))
        .and_then(|c| rp_app::kit::IDENTITY.get(c as usize).copied())
        .unwrap_or(FOCUS)
}

/// `text` cut to fit `w` pixels in `font`, on a character's boundary.
fn fit<'a>(font: &rp_draw::Font, text: &'a [u8], w: u16) -> &'a [u8] {
    let mut n = text.len();
    while n > 0 && font.width(&text[..n]) > w {
        n -= 1;
        while n > 0 && text[n] & 0xC0 == 0x80 {
            n -= 1;
        }
    }
    &text[..n]
}

impl Shell {
    /// Gives the organiser its memory ([`MEMORY`] bytes): the store starts
    /// unloaded, and the caller loads it ([`Shell::pim`]).
    pub fn give_apps(&mut self, memory: &'static mut [u8]) {
        if memory.len() < MEMORY {
            return;
        }
        *self.lent.store.get_mut() = Some(Store::new(memory));
    }

    /// The organiser's store, for the caller to load and write
    /// (`rp_pim::store`: `load_want`, `next_write`).
    pub fn pim(&mut self) -> Option<&mut Store<'static>> {
        self.lent.store.get_mut().as_mut()
    }

    /// The store finished loading (or its records changed outside the
    /// shell): reminders are looked for.
    pub fn pim_loaded(&mut self) {
        self.empty_loaded();
        self.apps.planned = None;
        self.reminders_tick();
        self.volume_loaded();
    }

    /// Its records changed outside the shell while it runs (LegacySync):
    /// reminders looked for, and what shows drawn again.
    pub fn pim_changed(&mut self) {
        self.pim_loaded();
        self.restate();
    }

    /// How the records stand with the PC changed (R940): LegacySync's app,
    /// if it is the one open, hears a tick and asks again; no other does,
    /// and it never asks by a clock.
    pub fn sync_changed(&mut self) {
        if self.screen == super::Screen::Program
            && self
                .open_n
                .is_some_and(|o| o.0 == rp_app::system::LEGACYSYNC)
        {
            self.prog_anim = Some(self.now);
        }
    }

    /// Now, as a day count and the day's minute.
    #[must_use]
    pub fn day_minute(&self) -> (i32, u16) {
        let t = self.time;
        (self.today(), u16::from(t.hour) * 60 + u16::from(t.minute))
    }

    /// The year (the shell's [`super::Time`] has none). Without it the year
    /// is the first from 2024 on whose date falls on the clock's weekday.
    pub fn set_year(&mut self, year: u16) {
        self.apps.year = Some(year);
    }

    /// Today, as a day count (days since 1970): what a program is opened
    /// on.
    #[must_use]
    pub fn today_days(&self) -> i32 {
        self.today()
    }

    /// Today, as a day count.
    pub(crate) fn today(&self) -> i32 {
        let t = self.time;
        let on = |year: i32| {
            date::days_from(Date {
                year,
                month: t.month.clamp(1, 12),
                day: t.day.max(1),
            })
        };
        match self.apps.year {
            Some(y) => on(i32::from(y)),
            None => (2024..2052)
                .map(on)
                .find(|&d| date::weekday(d) == t.weekday)
                .unwrap_or_else(|| on(2024)),
        }
    }

    /// Now, in local minutes from 1970.
    pub(crate) fn minute_now(&self) -> u32 {
        date::start_of(self.today()) + u32::from(self.time.hour) * 60 + u32::from(self.time.minute)
    }

    fn reminders_plan(&mut self) {
        let now = self.minute_now();
        let after = self.apps.checked.unwrap_or(now.saturating_sub(DAY_MIN));
        let mut next = after.saturating_add(PLAN_AHEAD);
        if let Some(s) = self.lent.store.borrow().as_ref() {
            for r in s.all(Kind::Appointment).chain(s.all(Kind::Task)) {
                if let Some(at) = remind::next(&r, after, next) {
                    next = next.min(at);
                }
            }
            let (before, on) = birthday_rule(s);
            for r in s.all(Kind::Contact).filter(|_| on) {
                remind::birthdays(&r, after, next, before, BIRTHDAY_AT, &mut |a| {
                    next = next.min(a.at);
                });
            }
        }
        // With none within the week, looked for again then.
        self.apps.next_due = Some(next);
    }

    /// The battery has just run out (2026-12-26, relayed: at 0% alarms and
    /// timers still ring, plain reminders don't, and one that came due shows
    /// as missed after charging). The minute goes to the card with the rest:
    /// the power may end before the dock.
    pub(crate) fn empty_began(&mut self) {
        let now = self.minute_now();
        self.apps.owed.get_or_insert(now);
        self.empty_keep();
    }

    /// The owed minute (0: none) into the store, once it is loaded.
    fn empty_keep(&mut self) {
        let m = self.apps.owed.unwrap_or(0).to_le_bytes();
        if let Some(s) = self.lent.store.get_mut().as_mut().filter(|s| s.loaded())
            && (m != [0; 4] || empty_kept(s).is_some())
        {
            rp_app::menu::save_to(s, EMPTY_NAME, &m);
        }
    }

    /// The store is there: a minute kept before the power ended is owed yet.
    fn empty_loaded(&mut self) {
        let kept = self.lent.store.get_mut().as_ref().and_then(empty_kept);
        if let Some(m) = kept {
            self.apps.look_back |= self.apps.owed.is_none_or(|o| m < o);
            self.apps.owed = Some(self.apps.owed.map_or(m, |o| o.min(m)));
        }
        self.empty_keep();
    }

    /// Power again: what was missed comes up, silent.
    pub(crate) fn empty_over(&mut self) {
        self.apps.owed = None;
        self.empty_keep();
        if self.apps.due[..usize::from(self.apps.n_due)]
            .iter()
            .any(|d| d.missed)
        {
            self.wake_for_alert();
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// `d` onto the banner ([`Apps::show`]); an alarm before the reminders
    /// waiting there: behind one left unanswered it only chimed, and with
    /// the banner full it was lost (R1182). Whether it is new.
    fn join(&mut self, mut d: Due) -> bool {
        let alarm = {
            let store = self.lent.store.borrow();
            let s = store.as_ref();
            s.and_then(|s| s.get(d.id).map(|r| ring_of(s, &r).0)) == Some(true)
        };
        // a plain one on an empty battery: shown as missed, no sound, no
        // light, and with the banner full it waits for room
        // (one waiting so already is still the same one)
        let aside = self.apps.snoozed[..usize::from(self.apps.n_snoozed)]
            .iter()
            .any(|s| s.0.id == d.id && s.0.missed);
        let owed = self.battery_empty() || self.apps.owed.is_some_and(|m| d.at >= m);
        d.missed |= aside || !alarm && owed;
        let n = usize::from(self.apps.n_due);
        if d.missed && n == DUE_MAX && self.apps.due.iter().all(|x| x.id != d.id) {
            let k = usize::from(self.apps.n_snoozed);
            // (once: a change of the records finds it again)
            if k < DUE_MAX && self.apps.snoozed[..k].iter().all(|s| s.0.id != d.id) {
                self.apps.snoozed[k] = (d, 0);
                self.apps.n_snoozed += 1;
            }
            return false;
        }
        if alarm && n == DUE_MAX && self.apps.due.iter().all(|x| x.id != d.id) {
            // the last one waiting makes room, back in five minutes
            let k = usize::from(self.apps.n_snoozed);
            if k < DUE_MAX {
                let back = self.minute_now() + SNOOZE_MIN[0];
                self.apps.snoozed[k] = (self.apps.due[n - 1], back);
                self.apps.n_snoozed += 1;
            }
            self.apps.n_due -= 1;
        }
        let new = self.apps.show(d);
        if new && alarm && !self.alarm_up() {
            let n = usize::from(self.apps.n_due);
            if let Some(k) = self.apps.due[..n].iter().position(|x| x.id == d.id) {
                self.apps.due[..=k].rotate_right(1);
            }
        }
        new
    }

    /// Whether record `id`'s alert is on the banner as missed: no sound.
    fn hushed(&self, id: u32) -> bool {
        self.apps.due[..usize::from(self.apps.n_due)]
            .iter()
            .any(|d| d.id == id && d.missed)
    }

    /// The clock's minute changed: alerts now due join the banner.
    pub(crate) fn reminders_tick(&mut self) {
        let now = self.minute_now();
        // Snoozed ones back when their time comes.
        let mut k = 0;
        while k < usize::from(self.apps.n_snoozed) {
            let (d, until) = self.apps.snoozed[k];
            let room = usize::from(self.apps.n_due) < DUE_MAX;
            if until <= now && (room || !d.missed) {
                let last = usize::from(self.apps.n_snoozed) - 1;
                self.apps.snoozed[k] = self.apps.snoozed[last];
                self.apps.n_snoozed -= 1;
                if self.join(d) {
                    self.apps.sound_due |= !self.hushed(d.id);
                    self.dirty(Rect::new(0, 0, W, H));
                }
            } else {
                k += 1;
            }
        }
        if self
            .lent
            .store
            .borrow()
            .as_ref()
            .is_none_or(|s| !s.loaded())
        {
            return;
        }
        // The next one due is worked out again only when the records
        // changed (P1): a minute's tick is one comparison.
        let changes = self.lent.store.borrow().as_ref().map(Store::changes);
        // The records changed: one made or moved so that its alert's time
        // is already past (an appointment ten minutes off with its alert a
        // quarter of an hour before; the user on the X51v, 2026-11-15)
        // reminds now, if that time was within the hour, as a phone shows
        // an alert it was late for.
        let changed = self.apps.planned != changes;
        if changed {
            self.apps.planned = changes;
            self.reminders_prune();
            self.reminders_plan();
        }
        let after = self.apps.checked.unwrap_or(now.saturating_sub(DAY_MIN));
        if !changed && self.apps.next_due.is_none_or(|n| n > now) {
            self.apps.checked = Some(now.max(after));
            // (a snoozed one back: it waited here, silent, for the next
            // reminder of any kind, R1182)
            if core::mem::take(&mut self.apps.sound_due) {
                self.alert_sounds();
            }
            return;
        }
        let from = if changed {
            after.min(now.saturating_sub(LATE_MIN))
        } else {
            after
        };
        // back from an empty battery: every one since it ran out, the plain
        // ones over by now too
        let back = core::mem::take(&mut self.apps.look_back);
        let owed = self.apps.owed.filter(|_| back);
        let from = owed.map_or(from, |m| from.min(m.saturating_sub(1)));
        let mut fresh = [NO_DUE; 2 * DUE_MAX];
        let mut n = 0;
        if let Some(s) = self.lent.store.borrow().as_ref() {
            let gone = &self.apps.gone;
            let (before, on) = birthday_rule(s);
            for r in s.all(Kind::Contact).filter(|_| on) {
                remind::birthdays(&r, from, now, before, BIRTHDAY_AT, &mut |a| {
                    let live = a.end > now || owed.is_some_and(|m| a.at >= m) && !ring_of(s, &r).0;
                    if (a.at > after || !gone.contains(&(a.id, a.at))) && live && n < fresh.len() {
                        fresh[n] = Due {
                            id: a.id,
                            at: a.at,
                            start: a.start,
                            missed: false,
                        };
                        n += 1;
                    }
                });
            }
            for r in s.all(Kind::Appointment).chain(s.all(Kind::Task)) {
                remind::alerts(&r, from, now, &mut |a| {
                    // Due since the last look (or missed by a change and
                    // not yet answered), and not already over.
                    let live = a.end > now || owed.is_some_and(|m| a.at >= m) && !ring_of(s, &r).0;
                    if (a.at > after || !gone.contains(&(a.id, a.at))) && live && n < fresh.len() {
                        fresh[n] = Due {
                            id: a.id,
                            at: a.at,
                            start: a.start,
                            missed: false,
                        };
                        n += 1;
                    }
                });
            }
        }
        let mut new = false;
        for d in &fresh[..n] {
            if self.join(*d) {
                new = true;
                self.apps.sound_due |= !self.hushed(d.id);
            }
        }
        self.apps.checked = Some(now);
        self.reminders_plan();
        if new {
            self.dirty(Rect::new(0, 0, W, H));
        }
        if self.apps.owed.is_some() && !self.battery_empty() {
            self.empty_over();
        }
        if core::mem::take(&mut self.apps.sound_due) {
            self.alert_sounds();
        }
    }

    /// The records changed: an alert waiting or snoozed whose record is
    /// gone, done (a task ticked while its banner showed), moved or no
    /// longer has that alert leaves the banner at once; a card for nothing
    /// is never left catching touches.
    fn reminders_prune(&mut self) {
        let store = self.lent.store.borrow();
        let Some(s) = store.as_ref() else { return };
        let (before, on) = birthday_rule(s);
        let still = |d: &Due| {
            s.get(d.id).is_some_and(|r| {
                let mut ok = false;
                remind::alerts(&r, d.at.saturating_sub(1), d.at, &mut |a| {
                    ok |= a.start == d.start;
                });
                if on {
                    remind::birthdays(
                        &r,
                        d.at.saturating_sub(1),
                        d.at,
                        before,
                        BIRTHDAY_AT,
                        &mut |a| {
                            ok |= a.start == d.start;
                        },
                    );
                }
                ok
            })
        };
        let had = self.apps.n_due;
        let mut n = 0;
        for k in 0..usize::from(self.apps.n_due) {
            if still(&self.apps.due[k]) {
                self.apps.due[n] = self.apps.due[k];
                n += 1;
            }
        }
        self.apps.n_due = n as u8;
        let mut m = 0;
        for k in 0..usize::from(self.apps.n_snoozed) {
            if still(&self.apps.snoozed[k].0) {
                self.apps.snoozed[m] = self.apps.snoozed[k];
                m += 1;
            }
        }
        self.apps.n_snoozed = m as u8;
        drop(store);
        if self.apps.n_due != had {
            self.apps.press = None;
            self.dirty(Rect::new(0, 0, W, H));
        }
    }

    /// An app program may have changed the records: the banner and the
    /// next alert follow at once, not at the next minute (one comparison
    /// when nothing changed).
    pub(crate) fn reminders_follow(&mut self) {
        let changes = self.lent.store.borrow().as_ref().map(Store::changes);
        if changes != self.apps.planned {
            self.reminders_tick();
        }
    }

    /// The next minute (local, from 1970) a reminder is due, a snoozed one
    /// comes back or the alerts are looked for again: the one time the
    /// device must be awake for (the clock's alarm when the OS sleeps:
    /// docs/design/notifications.md); `None` before the store is loaded.
    #[must_use]
    pub fn next_reminder(&self) -> Option<u32> {
        let snoozed = self.apps.snoozed[..usize::from(self.apps.n_snoozed)]
            .iter()
            .map(|s| s.1)
            .min();
        match (self.apps.next_due, snoozed) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The next minute the device must come out of its sleep for
    /// (`rp_kernel_power::rest`): [`Self::next_reminder`]'s, but on an empty
    /// battery only an alarm's, a snoozed one's too (the ruling,
    /// 2026-12-26). Looked for then, once a sleep; nothing is kept for it.
    #[must_use]
    pub fn next_wake(&self) -> Option<u32> {
        if !self.battery_empty() {
            return self.next_reminder();
        }
        let store = self.lent.store.borrow();
        let s = store.as_ref()?;
        let after = self.apps.checked.unwrap_or_else(|| self.minute_now());
        let end = after.saturating_add(PLAN_AHEAD);
        let mut next = None;
        let mut sooner = |at: u32| next = Some(next.map_or(at, |n: u32| n.min(at)));
        for (d, until) in &self.apps.snoozed[..usize::from(self.apps.n_snoozed)] {
            if s.get(d.id).is_some_and(|r| ring_of(s, &r).0) {
                sooner(*until);
            }
        }
        for r in s.all(Kind::Appointment).chain(s.all(Kind::Task)) {
            if ring_of(s, &r).0
                && let Some(at) = remind::next(&r, after, end)
            {
                sooner(at);
            }
        }
        let (before, on) = birthday_rule(s);
        for r in s.all(Kind::Contact).filter(|r| on && ring_of(s, r).0) {
            remind::birthdays(&r, after, end, before, BIRTHDAY_AT, &mut |a| sooner(a.at));
        }
        next
    }

    /// Whether a reminder has come up since this was last asked: the
    /// image plays its sound once for it (2026-11-15; the banner was
    /// silent).
    pub fn take_chime(&mut self) -> Option<Sound> {
        // The title bar's MUTE (R778) silences the chimes; an alarm still
        // rings (as a phone's does on silent: Windows Mobile's Off muted
        // it too, and an alarm missed for a muted song is worse)
        // (Settings > Sounds & notifications may keep an alarm muted too,
        // R781)
        let muted =
            self.volume_muted() && !(self.alarm_up() && self.system.sounds.alarms_through_mute);
        self.apps.chime.take().filter(|_| !muted)
    }

    /// Whether the OS may play its own sound now, as it starts or as it
    /// stops (R860): on in Settings > Sounds & notifications, not muted.
    #[must_use]
    pub const fn may_sound_itself(&self) -> bool {
        self.system.sounds.start_stop && !self.volume_muted()
    }

    /// The open program's next question for the radios (R667: the
    /// Wireless app's switch, search and pairing), taken: the OS's radio
    /// service does it in its own loop and answers by [`Shell::radio_note`].
    pub fn take_radio_ask(&mut self) -> Option<rp_app::radio::Ask> {
        let a = rp_app::radio::take_ask(&mut self.apps.radio)?;
        // the step it starts told on whatever screen is up (R724)
        self.radio_asked(a);
        Some(a)
    }

    /// A program's Sound row tapped (R411 "tap to hear"): its tone once,
    /// at the chime's level.
    pub(crate) fn play_tone(&mut self, tone: u8) {
        self.apps.chime = Some(Sound {
            // (the drivers' test's build has one more, 20 s long)
            tone: tone.min(5 + option_env!("RP_TODAY_DRIVERS").is_some() as u8),
            level: 100,
        });
    }

    /// The banner's first alert came up: one chime, or an alarm that rings
    /// rising until answered (the record's own choice, else its app's
    /// Settings, R411).
    fn alert_sounds(&mut self) {
        if self.apps.n_due == 0 {
            return;
        }
        let d = self.apps.due[0];
        // (behind an alarm just stopped)
        if d.missed {
            return;
        }
        self.wake_for_alert();
        // one already ringing rings on, as loud as it has got: a reminder
        // that joins behind it doesn't begin it again
        if self.alarm_up()
            && self
                .apps
                .ringing
                .is_some_and(|r| (r.id, r.at) == (d.id, d.at))
        {
            return;
        }
        let (alarm, tone) = {
            let store = self.lent.store.borrow();
            match store
                .as_ref()
                .and_then(|s| s.get(d.id).map(|r| ring_of(s, &r)))
            {
                Some(rt) => rt,
                None => return,
            }
        };
        if alarm {
            self.apps.ringing = Some(Ringing {
                id: d.id,
                at: d.at,
                tone,
                since: self.now,
                last: self.now,
                missed: false,
            });
            self.apps.chime = Some(Sound {
                tone,
                level: RISE_FROM as u8,
            });
        } else {
            self.apps.ringing = None;
            // Reminders' sounds off (Settings > Sounds & notifications,
            // R781): the banner alone
            if self.system.sounds.reminders {
                self.apps.chime = Some(Sound { tone, level: 100 });
            }
        }
    }

    /// The alarm's next ring, louder, until it is answered or rings out
    /// (missed after five minutes: the banner says so and is quiet).
    pub(crate) fn alarm_tick(&mut self) {
        let Some(mut r) = self.apps.ringing else {
            return;
        };
        if r.missed {
            return;
        }
        let first = self.apps.due[..usize::from(self.apps.n_due)].first();
        if first.is_none_or(|d| d.id != r.id || d.at != r.at) {
            self.apps.ringing = None;
            return;
        }
        let rung = self.now.wrapping_sub(r.since);
        if rung >= MISSED_MS {
            r.missed = true;
            self.apps.ringing = Some(r);
            self.dirty(Rect::new(0, 0, W, H));
            return;
        }
        if self.now.wrapping_sub(r.last) >= RING_EVERY_MS {
            r.last = self.now;
            let level = RISE_FROM + (100 - RISE_FROM) * rung.min(RISE_MS) / RISE_MS;
            self.apps.chime = Some(Sound {
                tone: r.tone,
                level: level as u8,
            });
            self.apps.ringing = Some(r);
        }
    }

    /// Whether the banner's first alert is an alarm ringing now (the card
    /// with STOP; rung out, it is the plain banner saying it was missed).
    pub(crate) fn alarm_up(&self) -> bool {
        self.apps.ringing.is_some_and(|r| !r.missed) && self.apps.n_due > 0
    }

    /// The banner's layout for what it shows.
    fn layout(&self) -> Layout {
        if self.alarm_up() { ALARM } else { LAYOUT }
    }

    /// Whether a reminder is showing.
    #[must_use]
    pub fn reminder_shown(&self) -> bool {
        self.apps.n_due > 0
    }

    /// A touch while the banner shows, before anything under it: a touch
    /// that goes down on the banner is the banner's to its lift (a key
    /// shown pressed under the pen; 5 MIN and 15 MIN snooze, DISMISS takes
    /// it away, OPEN takes it away and opens its app). `None` when the
    /// touch isn't the banner's.
    pub(crate) fn banner_input(&mut self, e: super::Input) -> Option<Action> {
        use super::Input;
        let lay = self.layout();
        let key = |x: u16, y: u16| lay.keys.iter().position(|k| k.contains_point(x, y));
        match e {
            Input::PenDown { x, y } => {
                if !self.reminder_shown() || !lay.card.contains_point(x, y) {
                    self.apps.down_on_banner = false;
                    return None;
                }
                self.apps.down_on_banner = true;
                self.apps.press = key(x, y).map(|k| k as u8);
                self.dirty(lay.card);
                Some(Action::Redraw)
            }
            Input::PenMove { x, y } if self.apps.down_on_banner => {
                let p = key(x, y).map(|k| k as u8);
                if p != self.apps.press {
                    self.apps.press = p;
                    self.dirty(lay.card);
                    return Some(Action::Redraw);
                }
                Some(Action::Nothing)
            }
            Input::PenUp { x, y } if self.apps.down_on_banner => {
                self.apps.down_on_banner = false;
                let pressed = self.apps.press.take();
                self.dirty(lay.card);
                match key(x, y) {
                    Some(k) if pressed == Some(k as u8) && self.reminder_shown() => {
                        Some(self.banner_key(k))
                    }
                    _ => Some(Action::Redraw),
                }
            }
            _ => None,
        }
    }

    /// Whether an alarm rings over the lock: its card is answered there, the
    /// PIN still asked for everything else (the pick A, 2026-12-26, R1182).
    #[must_use]
    pub fn alarm_on_lock(&self) -> bool {
        self.lock.is_some() && self.alarm_up()
    }

    /// Input while an alarm rings over the lock: the card's keys by stylus;
    /// without looking, any arrow or program button snoozes five minutes and
    /// the D-pad's middle held a second stops it (a short press does
    /// nothing, so a fumble never turns an alarm off). The pad under the
    /// card takes nothing. `None` with no alarm there.
    pub(crate) fn alarm_lock_input(&mut self, e: super::Input) -> Option<Action> {
        use super::{Input, Key};
        if !self.alarm_on_lock() {
            // rung out with the pen or the middle still down on it
            self.enter_up();
            if core::mem::take(&mut self.apps.down_on_banner) {
                self.apps.press = None;
                return Some(Action::Nothing);
            }
            return None;
        }
        // (a digit under the pen as the card came: let go)
        if let Some(l) = self.lock.as_mut() {
            l.pressed = None;
        }
        Some(match e {
            Input::Key(Key::Enter | Key::Wireless) => Action::Nothing,
            Input::Key(_) => self.banner_key(1),
            Input::Held(Key::Enter) => {
                self.apps.stop_at = Some(self.now.wrapping_add(STOP_HOLD_MS));
                self.apps.press = Some(0);
                self.dirty(ALARM.card);
                Action::Redraw
            }
            e => self.banner_input(e).unwrap_or(Action::Nothing),
        })
    }

    /// The D-pad's middle let go: a hold not yet a second long stops
    /// nothing. Whether the card changed.
    pub fn enter_up(&mut self) -> bool {
        let held = self.apps.stop_at.take().is_some();
        if held {
            self.apps.press = None;
            self.dirty(ALARM.card);
        }
        held
    }

    /// The middle held its whole second on an alarm over the lock: stopped.
    pub(crate) fn alarm_hold_tick(&mut self) -> Option<Action> {
        let at = self.apps.stop_at?;
        if !self.alarm_on_lock() {
            self.enter_up();
            return None;
        }
        if self.now.wrapping_sub(at) >= 1 << 31 {
            return None;
        }
        self.enter_up();
        Some(self.banner_key(0))
    }

    /// The banner's key `k` (0 5 MIN, 1 15 MIN, 2 DISMISS, 3 OPEN) on its
    /// first alert.
    fn banner_key(&mut self, k: usize) -> Action {
        let d = self.apps.due[0];
        // The ringing card's keys: STOP (as DISMISS), then 5, 10 and 15
        // minutes' snooze.
        let alarm = self.alarm_up();
        self.apps.ringing = None;
        let (k, snooze) = if alarm {
            match k {
                0 => (2, None),
                k => (0, ALARM_SNOOZE_MIN.get(k - 1).copied()),
            }
        } else {
            (k, SNOOZE_MIN.get(k).copied())
        };
        // Open goes to its app: Calendar, or Tasks for a task.
        let task = self
            .lent
            .store
            .borrow()
            .as_ref()
            .and_then(|s| s.get(d.id))
            .is_some_and(|r| r.kind == Kind::Task);
        self.apps.due.copy_within(1.., 0);
        self.apps.n_due -= 1;
        self.apps.gone.copy_within(..3, 1);
        self.apps.gone[0] = (d.id, d.at);
        if let Some(m) = snooze
            && usize::from(self.apps.n_snoozed) < DUE_MAX
        {
            self.apps.snoozed[usize::from(self.apps.n_snoozed)] = (d, self.minute_now() + m);
            self.apps.n_snoozed += 1;
        }
        self.dirty(Rect::new(0, 0, W, H));
        // The next waiting alert, if any, rings in its own way.
        if self.apps.n_due > 0 && alarm {
            self.alert_sounds();
        }
        if k == 3 && self.programs {
            Action::OpenProgram(if task { 2 } else { 0 })
        } else {
            Action::Redraw
        }
    }

    /// The shade's reminders (R448): the first one waiting, its title and
    /// app and time, with how many more; or that none waits.
    pub(crate) fn shade_reminders(
        &self,
        f: &mut Frame,
        x: u16,
        y: u16,
        w: u16,
        ui: &'static rp_draw::Font,
        label: &'static rp_draw::Font,
    ) {
        let store = self.lent.store.borrow();
        let first = (self.apps.n_due > 0)
            .then(|| self.apps.due[0])
            .and_then(|d| Some((d, store.as_ref()?.get(d.id)?)));
        let Some((d, r)) = first else {
            f.text(x, y, ui, DIM, b"No reminders");
            return;
        };
        let mut who = [0u8; 64];
        let title = match r.kind {
            Kind::Contact => person_name(&r, &mut who),
            _ => r.title_shown(),
        };
        let title = if title.is_empty() {
            &b"Reminder"[..]
        } else {
            title
        };
        f.text(x, y, ui, TEXT, fit(ui, title, w));
        let m = d.start % DAY_MIN;
        let mut line = Line::new().push(match r.kind {
            Kind::Task => &b"TASKS  "[..],
            Kind::Contact => b"BIRTHDAY  ",
            _ => b"CALENDAR  ",
        });
        line = line.push(
            self.region
                .time((m / 60) as u8, (m % 60) as u8, true)
                .as_bytes(),
        );
        if self.apps.n_due > 1 {
            line = line
                .push(b"   +")
                .num(i32::from(self.apps.n_due) - 1)
                .push(b" MORE");
        }
        f.text(x, y + 22, label, DIM, fit(label, line.as_bytes(), w));
    }

    /// The reminder banner over whatever screen is up.
    pub(crate) fn banner_scene(&self, f: &mut Frame) {
        if self.apps.n_due == 0 {
            return;
        }
        let d = self.apps.due[0];
        let store = self.lent.store.borrow();
        let Some(s) = store.as_ref() else { return };
        let Some(r) = s.get(d.id) else { return };
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        if self.alarm_up() {
            return self.alarm_scene(f, s, &r, d);
        }
        let lay = LAYOUT;
        let card = lay.card;
        panel::draw_sheet(f, card, self.glass, self.light());
        // The record's colour as a bar down its words (colour never alone:
        // the app's name says it too).
        f.push(Cmd::Fill {
            r: Rect::new(card.x + 12, card.y + 10, 5, 66),
            color: colour_of(s, &r),
        });
        let task = r.kind == Kind::Task;
        let person = r.kind == Kind::Contact;
        let now = self.minute_now();
        let x = card.x + 28;
        // The head: the app, when it starts in words, how many wait.
        let missed = self.apps.ringing.is_some_and(|g| g.missed && g.id == d.id);
        let mut head = Line::new().push(if missed {
            &b"MISSED ALARM  "[..]
        } else if d.missed {
            b"MISSED  "
        } else if person {
            b"BIRTHDAY  "
        } else if task {
            b"TASKS  "
        } else {
            b"CALENDAR  "
        });
        head = if d.missed {
            // (its time is on the last line)
            head.push(if person {
                &b"BIRTHDAY"[..]
            } else if task {
                b"TASKS"
            } else {
                b"CALENDAR"
            })
        } else if d.start > now {
            let m = d.start - now;
            if m < 60 {
                head.push(b"IN ").num(m as i32).push(b" MIN")
            } else if m < DAY_MIN {
                head.push(b"IN ").num(m.div_ceil(60) as i32).push(b" H")
            } else {
                head.push(b"IN ")
                    .num(m.div_ceil(DAY_MIN) as i32)
                    .push(b" DAYS")
            }
        } else if task {
            head.push(b"DUE NOW")
        } else {
            head.push(b"NOW")
        };
        let more = usize::from(self.apps.n_due) - 1;
        if more > 0 {
            head = head.push(b"  +").num(more as i32);
        }
        // The words' right edge: the card's.
        let right = card.x + card.w - 12;
        f.text(
            x,
            card.y + 22,
            label,
            FOCUS,
            fit(label, head.as_bytes(), right - x),
        );
        let mut who = [0u8; 64];
        let title = if person {
            person_name(&r, &mut who)
        } else {
            r.title_shown()
        };
        let title = if title.is_empty() && task {
            &b"Task"[..]
        } else if title.is_empty() {
            &b"Appointment"[..]
        } else {
            title
        };
        f.text(x, card.y + 48, ui, TEXT, fit(ui, title, right - x));
        // When (its day if not today) and where.
        let m = d.start % DAY_MIN;
        let mut when = Line::new();
        let day = date::day_of(d.start);
        if day != self.today() {
            let wd = date::WEEKDAYS[usize::from(date::weekday(day)) % 7].as_bytes();
            when = when.push(wd).push(b" ");
        }
        if person || (!task && r.num(tag::ALL_DAY) == Some(1)) {
            when = when.push(b"All day");
        } else {
            when = when.push(
                self.region
                    .time((m / 60) as u8, (m % 60) as u8, true)
                    .as_bytes(),
            );
        }
        let place = if task { &b""[..] } else { r.text(tag::PLACE) };
        if !place.is_empty() {
            when = when.push(b"   ").push(place);
        }
        f.text(
            x,
            card.y + 70,
            label,
            DIM,
            fit(label, when.as_bytes(), right - x),
        );
        // The keys: the apps' Aero keys, OPEN the blue glow.
        let look = self.program_look();
        let names: [&[u8]; 4] = [b"5 MIN", b"15 MIN", b"DISMISS", b"OPEN"];
        for (k, (rr, word)) in lay.keys.iter().zip(names).enumerate() {
            let down = self.apps.press == Some(k as u8);
            let art = if k == 3 {
                look.on
            } else if down {
                look.key_down
            } else {
                look.key
            };
            f.push(Cmd::Panel {
                r: *rr,
                art,
                cut: 0,
                left: 0,
            });
            if k == 3 && down {
                f.push(Cmd::Outline {
                    r: *rr,
                    color: TEXT,
                });
            }
            let w = label.width(word);
            f.text(
                rr.x + rr.w.saturating_sub(w) / 2,
                rr.y + rr.h / 2 + 5,
                label,
                TEXT,
                word,
            );
        }
    }
}

impl Shell {
    /// The ringing card (`r411-alarm-ringing`, the pick): its app and
    /// when, the time large, what it is, its tone getting louder, STOP
    /// wide and the three snoozes.
    fn alarm_scene(&self, f: &mut Frame, s: &Store<'_>, r: &Rec<'_>, d: Due) {
        let (ui, label) = (self.fonts.ui, self.fonts.label);
        let card = ALARM.card;
        panel::draw_sheet(f, card, self.glass, self.light());
        f.push(Cmd::Fill {
            r: Rect::new(card.x + 18, card.y + 18, 5, 44),
            color: colour_of(s, r),
        });
        let x = card.x + 34;
        let right = card.x + card.w - 18;
        let task = r.kind == Kind::Task;
        let person = r.kind == Kind::Contact;
        let head = Line::new().push(b"ALARM - ").push(if person {
            &b"BIRTHDAY"[..]
        } else if task {
            b"TASKS"
        } else {
            b"CALENDAR"
        });
        f.text(
            x,
            card.y + 36,
            label,
            FOCUS,
            fit(label, head.as_bytes(), right - x),
        );
        let m = d.start % DAY_MIN;
        let start = self.region.time((m / 60) as u8, (m % 60) as u8, true);
        let now = self.minute_now();
        let mut when = Line::new();
        when = if person {
            when.push(b"Birthday")
        } else if d.start > now {
            let left = d.start - now;
            if left < 60 {
                when.push(b"In ").num(left as i32).push(b" min, ")
            } else {
                when.push(b"In ")
                    .num(left.div_ceil(60) as i32)
                    .push(b" h, ")
            }
            .push(start.as_bytes())
        } else {
            when.push(b"Now, ").push(start.as_bytes())
        };
        f.text(x, card.y + 60, ui, DIM, fit(ui, when.as_bytes(), right - x));
        // The time now, large.
        let t = self.time;
        let clock = self.region.time(t.hour, t.minute, true);
        let big = self.fonts.big;
        let w = big.width(clock.as_bytes());
        f.text(
            card.x + card.w.saturating_sub(w) / 2,
            card.y + 150,
            big,
            TEXT,
            clock.as_bytes(),
        );
        let mut who = [0u8; 64];
        let title = if person {
            person_name(r, &mut who)
        } else {
            r.title_shown()
        };
        let title: &[u8] = if title.is_empty() { b"Alarm" } else { title };
        let title = fit(self.fonts.title, title, card.w - 40);
        let tw = self.fonts.title.width(title);
        f.text(
            card.x + card.w.saturating_sub(tw) / 2,
            card.y + 196,
            self.fonts.title,
            TEXT,
            title,
        );
        let tone = self.apps.ringing.map_or(0, |g| g.tone);
        let sub = Line::new()
            .push(rp_app::menu::TONE_NAMES[usize::from(tone).min(5)])
            .push(b", getting louder");
        let sw = label.width(sub.as_bytes());
        f.text(
            card.x + card.w.saturating_sub(sw) / 2,
            card.y + 222,
            label,
            DIM,
            sub.as_bytes(),
        );
        let look = self.program_look();
        let names: [&[u8]; 4] = [b"STOP", b"5 MIN", b"10 MIN", b"15 MIN"];
        for (k, (rr, word)) in ALARM.keys.iter().zip(names).enumerate() {
            let down = self.apps.press == Some(k as u8);
            let art = if k == 0 {
                look.on
            } else if down {
                look.key_down
            } else {
                look.key
            };
            f.push(Cmd::Panel {
                r: *rr,
                art,
                cut: 0,
                left: 0,
            });
            if k == 0 && down {
                f.push(Cmd::Outline {
                    r: *rr,
                    color: TEXT,
                });
            }
            let w = label.width(word);
            f.text(
                rr.x + rr.w.saturating_sub(w) / 2,
                rr.y + rr.h / 2 + 5,
                label,
                TEXT,
                word,
            );
        }
    }
}

/// The minute [`EMPTY_NAME`] keeps, if one is owed.
fn empty_kept(s: &Store<'static>) -> Option<u32> {
    let mut b = [0u8; 4];
    (rp_app::menu::load_from(s, EMPTY_NAME, &mut b) && b != [0; 4]).then(|| u32::from_le_bytes(b))
}

/// An app's settings bytes from the store (`rp_app::menu::save`'s record).
fn app_settings<const N: usize>(s: &Store<'_>, app: &[u8]) -> Option<[u8; N]> {
    let mut name = [0u8; 32];
    let n = rp_app::menu::settings_name(app, &mut name);
    let r = s
        .all(Kind::Data)
        .find(|r| r.text(tag::NAME) == &name[..n])?;
    let t = r.text(tag::TEXT);
    let mut out = [0u8; N];
    let k = t.len().min(N);
    out[..k].copy_from_slice(&t[..k]);
    Some(out)
}

/// Contacts' birthday rule (R411): how many days ahead, and whether on.
/// Its Settings' "Remind me": 0 off, 1 on the day, 2 the day before (the
/// day before when never set, as the page shows).
fn birthday_rule(s: &Store<'_>) -> (u32, bool) {
    let when = app_settings::<4>(s, b"Contacts").map_or(2, |v| v[1]);
    (u32::from(when == 2), when != 0)
}

/// How `r` rings: an alarm or not, and its tone. Its own `RING` and `TONE`,
/// else its app's Settings (Calendar's, Tasks', Contacts' birthdays).
fn ring_of(s: &Store<'_>, r: &Rec<'_>) -> (bool, u8) {
    let own = (
        r.text(tag::RING).first().copied(),
        r.text(tag::TONE).first().copied(),
    );
    let app = match r.kind {
        Kind::Task => app_settings::<2>(s, b"Tasks").map(|v| (v[0], v[1])),
        Kind::Contact => app_settings::<4>(s, b"Contacts").map(|v| (v[2], v[3])),
        _ => app_settings::<3>(s, b"Calendar").map(|v| (v[1], v[2])),
    }
    .unwrap_or((0, 0));
    let ring = own.0.unwrap_or(app.0);
    let tone = own.1.unwrap_or(app.1).min(5);
    (
        rp_app::menu::Ring::of(ring) == rp_app::menu::Ring::Alarm,
        tone,
    )
}

/// A person's name, first then last, into `out`.
fn person_name<'a>(r: &Rec<'_>, out: &'a mut [u8; 64]) -> &'a [u8] {
    let mut n = 0;
    for part in [r.text(tag::FIRST), r.text(tag::LAST)] {
        if part.is_empty() {
            continue;
        }
        if n > 0 && n < out.len() {
            out[n] = b' ';
            n += 1;
        }
        for &c in part {
            if n < out.len() {
                out[n] = c;
                n += 1;
            }
        }
    }
    &out[..n]
}

#[cfg(test)]
impl Shell {
    /// The first waiting alert's occurrence start (the tests').
    pub(crate) fn apps_due_start(&self) -> Option<u32> {
        (self.apps.n_due > 0).then_some(self.apps.due[0].start)
    }

    /// The banner's card and keys (the tests').
    pub(crate) fn banner_layout(&self) -> (Rect, [Rect; 4]) {
        let l = self.layout();
        (l.card, l.keys)
    }
}
