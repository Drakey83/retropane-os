//! The radios' steps told as they happen, on any screen (R724: the owner,
//! kit os-0020, "there are no pop up menus that tell you in real time what
//! the wifi/bt button is doing").
//!
//! **Rule 0:** Windows Mobile 5's Wireless Manager says "Turning on..."
//! under its own button only, and nothing once you leave it; Android's
//! quick-settings tile says "Turning on..." in its subtitle and its status
//! bar shows an icon, with no word when a headset connects; iOS shows a
//! card when its own headphones connect, nothing for the radio itself.
//! Ours: every step in the OS's one notice (the soft-key bar's, in the
//! style the owner picked), wherever he is: turning on, looking, connecting
//! to the device by name, connected, dropped, joined, refused, so a tap
//! never goes unanswered, and a link that drops while he is in a game's
//! menu or another app says so. A step that takes time stays up until its
//! end (a search's 10 s, a page's 5 s), then the result for the usual two
//! seconds; a note repeated (the radios told again as a program opens)
//! says nothing.
use rp_app::radio::{Ask, Note};

use super::{Screen, Shell};

/// A step under way shows until it ends, at most this long.
const BUSY_MS: u32 = 15_000;
/// A result shows this long.
const DONE_MS: u32 = 2_500;

/// The step under way: only which, never an ask's PIN or password (they
/// stay in the ask, on their way to the radio service, and nowhere else).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Busy {
    Search,
    Connect(u8),
    Other,
}

/// A network's name as kept to tell a join once (FNV-1a).
pub(crate) fn net_hash(name: &[u8]) -> u32 {
    name.iter().fold(0x811C_9DC5u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// The words' room (the notice's).
pub(crate) const WORDS: usize = 40;

impl Shell {
    /// An app's ask for the radios, as it goes to the radio service: the
    /// step it starts told.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn radio_asked(&mut self, a: Ask) {
        let mut name = [0u8; 32];
        self.radio_busy = None;
        match a {
            Ask::Power(true) => self.radio_say(&[b"Bluetooth: turning on..."], BUSY_MS),
            Ask::Power(false) => self.radio_say(&[b"Bluetooth: turning off"], DONE_MS),
            Ask::Search => self.radio_say(&[b"Bluetooth: looking for devices..."], BUSY_MS),
            Ask::Connect(id) => {
                let n = self.device_name(id, &mut name);
                self.radio_say(&[b"Connecting to ", &name[..n], b"..."], BUSY_MS);
            }
            Ask::Disconnect(id) => {
                let n = self.device_name(id, &mut name);
                self.radio_say(&[b"Disconnecting ", &name[..n]], DONE_MS);
            }
            Ask::Pair { .. } => self.radio_say(&[b"Bluetooth: pairing..."], BUSY_MS),
            Ask::WifiPower(true) => self.radio_say(&[b"Wi-Fi: turning on..."], BUSY_MS),
            Ask::WifiPower(false) => self.radio_say(&[b"Wi-Fi: turning off"], DONE_MS),
            Ask::WifiJoin | Ask::WifiSave { .. } => {
                self.radio_say(&[b"Wi-Fi: joining..."], BUSY_MS)
            }
            Ask::WifiLeave => self.radio_say(&[b"Wi-Fi: disconnecting"], DONE_MS),
            _ => {}
        }
        self.radio_busy = match a {
            Ask::Search => Some(Busy::Search),
            Ask::Connect(id) => Some(Busy::Connect(id)),
            Ask::Pair { .. }
            | Ask::Power(true)
            | Ask::WifiPower(true)
            | Ask::WifiJoin
            | Ask::WifiSave { .. } => Some(Busy::Other),
            _ => None,
        };
    }

    /// A radio's note, before the shell keeps it: what changed told
    /// (a note that changes nothing, as each program opening hears them
    /// all again, says nothing).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn radio_heard(&mut self, n: Note) {
        let busy = self.radio_busy;
        match n {
            Note::Radios { wifi, bt } => {
                let was = self.radio_seen.replace((wifi, bt));
                match was {
                    Some((_, b)) if b != bt => self.radio_say(
                        &[if bt {
                            b"Bluetooth on"
                        } else {
                            b"Bluetooth off"
                        }],
                        DONE_MS,
                    ),
                    Some((w, _)) if w != wifi => {
                        self.radio_say(&[if wifi { b"Wi-Fi on" } else { b"Wi-Fi off" }], DONE_MS);
                    }
                    _ => {}
                }
            }
            Note::Found {
                id,
                name,
                len,
                paired: true,
                connected,
                ..
            } => {
                let before = self.devices.iter().flatten().find_map(|d| match *d {
                    Note::Found {
                        id: i, connected, ..
                    } if i == id => Some(connected),
                    _ => None,
                });
                let words = &name[..usize::from(len).min(32)];
                let words: &[u8] = if words.is_empty() {
                    b"The device"
                } else {
                    words
                };
                match (before, connected) {
                    (Some(false) | None, true) => self.radio_say(&[words, b" connected"], DONE_MS),
                    (Some(true), false) => self.radio_say(&[words, b" disconnected"], DONE_MS),
                    // a connection asked and not made: said, not left
                    // "connecting" until the notice ends
                    (Some(false), false) if busy == Some(Busy::Connect(id)) => {
                        self.radio_say(&[words, b": no answer"], DONE_MS);
                    }
                    _ => {}
                }
            }
            Note::SearchDone if busy == Some(Busy::Search) => {
                self.radio_say(&[b"Bluetooth: search done"], DONE_MS)
            }
            Note::Paired => self.radio_say(&[b"Bluetooth: paired"], DONE_MS),
            Note::WrongPin => self.radio_say(&[b"Not paired: the PIN didn't match"], DONE_MS),
            Note::TimedOut => self.radio_say(&[b"Not paired: no answer"], DONE_MS),
            Note::WifiJoined { name, len, .. } => {
                let n = usize::from(len).min(name.len());
                let h = net_hash(&name[..n]);
                if self.radio_net.replace(h) != Some(h) {
                    self.radio_say(&[b"Wi-Fi: connected to ", &name[..n]], DONE_MS);
                }
            }
            Note::WifiLeft => {
                self.radio_net = None;
                self.radio_say(&[b"Wi-Fi: disconnected"], DONE_MS);
            }
            // a network new to this power-on, while none is joined: noted
            // for the scan's end (Windows Mobile's "new network detected")
            Note::Net {
                name,
                len,
                b_joins: true,
                saved: false,
                ..
            } if self.radio_net.is_none() && len > 0 => {
                let n = usize::from(len).min(name.len());
                let h = net_hash(&name[..n]);
                if !self.nets_told.contains(&h) {
                    let at = usize::from(self.nets_new.0) % self.nets_told.len();
                    self.nets_told[at] = h;
                    self.nets_new.0 = self.nets_new.0.wrapping_add(1);
                    self.nets_new.1 = self.nets_new.1.saturating_add(1);
                    if self.nets_new.1 == 1 {
                        self.nets_name = (name, len);
                    }
                }
            }
            Note::ScanDone => {
                let new = core::mem::take(&mut self.nets_new.1);
                if new > 0 && self.radio_net.is_none() {
                    let (name, len) = self.nets_name;
                    if new == 1 {
                        let n = usize::from(len).min(name.len());
                        self.radio_say(&[b"Wi-Fi: ", &name[..n], b" is nearby"], DONE_MS);
                    } else {
                        let d = [b'0' + new.min(9), 0];
                        let more: &[u8] = if new > 9 { b"+" } else { b"" };
                        self.radio_say(
                            &[b"Wi-Fi: ", &d[..1], more, b" new networks nearby"],
                            DONE_MS,
                        );
                    }
                }
            }
            Note::WifiRefused(rp_app::radio::WifiWhy::LowBattery) => {
                self.radio_say(&[b"Wi-Fi off: the battery is low"], DONE_MS);
            }
            Note::WifiRefused(_) => self.radio_say(&[b"Wi-Fi: couldn't join"], DONE_MS),
            _ => {}
        }
    }

    /// A paired device's name by its number, if the shell has heard of it.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    fn device_name(&self, id: u8, out: &mut [u8; 32]) -> usize {
        let found = self.devices.iter().flatten().find_map(|d| match *d {
            Note::Found {
                id: i, name, len, ..
            } if i == id => Some((name, len)),
            _ => None,
        });
        match found {
            Some((name, len)) if len > 0 => {
                let n = usize::from(len).min(32);
                out[..n].copy_from_slice(&name[..n]);
                n
            }
            _ => {
                out[..10].copy_from_slice(b"the device");
                10
            }
        }
    }

    /// The words shown in the OS's notice for `ms` (a step under way when
    /// longer than a result's).
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub(crate) fn radio_say(&mut self, parts: &[&[u8]], ms: u32) {
        let mut k = 0;
        for &b in parts.iter().flat_map(|p| p.iter()) {
            if k < WORDS {
                self.radio_words[k] = b;
                k += 1;
            }
        }
        self.radio_len = k as u8;
        // a result said: the step under way is over
        if ms <= DONE_MS {
            self.radio_busy = None;
        }
        // the Wireless button's card up: said on it, not twice (R724)
        if self.wl_card_up() {
            self.wl_said();
            return;
        }
        // the Wireless app up: said on its own rows, not twice (R757)
        if self.screen == Screen::Program
            && self
                .program
                .borrow()
                .as_ref()
                .is_some_and(rp_app::Program::shows_radios)
        {
            return;
        }
        self.notice_not_yet = false;
        self.notice = Some(("", self.now.wrapping_add(ms)));
        self.dirty(self.notice_area());
    }

    /// The radio's last words, said on the Wireless button's card.
    pub(crate) fn radio_said(&self) -> &[u8] {
        &self.radio_words[..usize::from(self.radio_len)]
    }

    /// The radio's words, if the notice up is the radio's.
    pub(crate) fn radio_words(&self) -> Option<&[u8]> {
        match self.notice {
            Some(("", _)) if self.radio_len > 0 => {
                Some(&self.radio_words[..usize::from(self.radio_len)])
            }
            _ => None,
        }
    }
}
