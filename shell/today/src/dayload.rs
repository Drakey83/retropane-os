//! The ten days' hours of Weather's day page (R476) brought to the shell:
//! from the card at start, else from Open-Meteo by the X51v itself, over
//! whichever way there is to the internet (Wi-Fi, or the dock's relay
//! dialing for it).
//!
//! Iterate, don't imitate (rule 0): a phone's weather app wakes a thread,
//! takes the whole answer into memory, parses it, and writes a database.
//! Ours reads the answer as it comes, 2 KB a pass of the shell's loop, into
//! the 1.1 KB the page draws from, and keeps those same bytes on the card:
//! no thread, no buffer for the answer, one small file.
//!
//! The card and the network are given each pass, so all of it runs on the
//! PC in the tests below.

use crate::streetload::{Came, Net};
use rp_fat::AnyVolume;
use rp_hal_api::BlockDevice;
use rp_shell::Shell;
use rp_weather::dayhours::{self, DayHours, FILE, PATH, Reader};

/// Read in a pass at most.
const BITE: usize = 2048;
/// An answer is waited for so long (ms).
const PATIENCE: u64 = 30_000;
/// The connection was another's: asked for again after (ms).
const REST: u64 = 2_000;

/// What a pass works with.
pub struct With<'a, D, N> {
    /// The card and where its volume starts.
    pub card: Option<(&'a mut D, u32)>,
    /// The network.
    pub net: &'a mut N,
    /// Working space (the file and a card write's: 4 KB at least).
    pub scratch: &'a mut [u8],
    /// Something moves or the stylus is down: nothing is written.
    pub busy: bool,
    /// Milliseconds.
    pub now: u64,
}

/// What a pass came to, for the log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Did {
    /// Nothing to say.
    Nothing,
    /// Asked for.
    Asked,
    /// In: so many bytes read, in so long (ms).
    Came(u32, u64),
    /// Not to be had: so many bytes read.
    Missed(u32),
    /// Kept on the card, or not.
    Kept(bool),
}

/// The hours on their way.
pub struct Loader {
    reader: Reader,
    hours: DayHours,
    /// Asked for at.
    since: Option<u64>,
    bytes: u32,
    rest: u64,
    /// The card's copy is still to be written.
    owed: bool,
}

impl Loader {
    /// Nothing asked for.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            reader: Reader::START,
            hours: DayHours::EMPTY,
            since: None,
            bytes: 0,
            rest: 0,
            owed: false,
        }
    }

    /// The card's copy into the shell, once at start: whether it was used.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn kept<D: BlockDevice>(&mut self, shell: &mut Shell, card: D, start: u32) -> bool {
        let mut b = [0u8; FILE];
        read(card, start, &mut b).is_some()
            && self.hours.read(&b)
            && shell.day_hours_kept(&self.hours)
    }

    /// One step.
    #[inline(never)]
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn pass<D: BlockDevice, N: Net>(
        &mut self,
        shell: &mut Shell,
        w: &mut With<'_, D, N>,
    ) -> Did {
        let Some(since) = self.since else {
            if self.owed && !w.busy {
                self.owed = false;
                return Did::Kept(self.keep(w));
            }
            return self.ask(shell, w);
        };
        let Some(room) = w.scratch.get_mut(..BITE) else {
            return Did::Nothing;
        };
        match w.net.read(room) {
            Came::Bytes(n) => {
                self.bytes += n as u32;
                self.reader.feed(&room[..n.min(BITE)], &mut self.hours);
                if !self.reader.over() {
                    return Did::Nothing;
                }
            }
            Came::Wait if w.now.saturating_sub(since) < PATIENCE => return Did::Nothing,
            Came::Wait | Came::End => {}
        }
        w.net.done();
        self.since = None;
        if self.reader.end(&mut self.hours) {
            shell.day_hours(Some(&self.hours));
            self.owed = true;
            Did::Came(self.bytes, w.now.saturating_sub(since))
        } else {
            shell.day_hours(None);
            Did::Missed(self.bytes)
        }
    }

    fn ask<D, N: Net>(&mut self, shell: &mut Shell, w: &mut With<'_, D, N>) -> Did {
        let online = w.net.online();
        shell.day_hours_online(online);
        if w.now < self.rest || !online {
            return Did::Nothing;
        }
        let Some((lat, lon)) = shell.day_hours_wanted() else {
            return Did::Nothing;
        };
        let mut url = [0u8; dayhours::URL];
        let n = dayhours::url(lat, lon, &mut url);
        if !w.net.ask(&url[..n]) {
            self.rest = w.now + REST;
            return Did::Nothing;
        }
        self.reader.begin(lat, lon, &mut self.hours);
        (self.since, self.bytes) = (Some(w.now), 0);
        Did::Asked
    }

    #[inline(never)]
    fn keep<D: BlockDevice, N>(&self, w: &mut With<'_, D, N>) -> bool {
        let Some((d, start)) = w.card.as_mut() else {
            return false;
        };
        let Some((file, room)) = w.scratch.split_first_chunk_mut::<FILE>() else {
            return false;
        };
        if room.len() < BITE {
            return false;
        }
        self.hours.write(file);
        AnyVolume::mount(&mut **d, *start).is_ok_and(|mut v| v.put(PATH, file, room).is_ok())
    }
}

impl Default for Loader {
    fn default() -> Self {
        Self::new()
    }
}

fn read<D: BlockDevice>(card: D, start: u32, out: &mut [u8; FILE]) -> Option<()> {
    let mut vol = AnyVolume::mount(card, start).ok()?;
    crate::cardread::with(|scratch| {
        let mut at = 0;
        let (size, _) = vol
            .read_range(PATH, 0, FILE as u64, scratch, &mut |c| {
                if let Some(o) = out.get_mut(at..at + c.len()) {
                    o.copy_from_slice(c);
                }
                at += c.len();
            })
            .ok()?;
        (size == FILE as u64 && at == FILE).then_some(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kept::tests::{Card, card, exfat_card};

    const ANSWER: &[u8] = include_bytes!("../../weather/tests/data/open-meteo-days-made.json");

    const FORECAST: &[u8] = include_bytes!("../../weather/tests/data/open-meteo-seattle.json");

    /// The server: its answer, how much of it comes, and how.
    struct Server {
        up: bool,
        taken: bool,
        silent: bool,
        cut: usize,
        at: Option<usize>,
        asked: Vec<String>,
    }

    impl Server {
        const fn new() -> Self {
            Self {
                up: true,
                taken: false,
                silent: false,
                cut: usize::MAX,
                at: None,
                asked: Vec::new(),
            }
        }
    }

    impl Net for Server {
        fn online(&self) -> bool {
            self.up
        }
        fn ask(&mut self, url: &[u8]) -> bool {
            assert!(self.at.is_none(), "one answer at a time");
            if self.taken {
                return false;
            }
            self.asked.push(String::from_utf8(url.to_vec()).unwrap());
            self.at = Some(0);
            true
        }
        fn read(&mut self, out: &mut [u8]) -> Came {
            let at = self.at.expect("asked");
            if self.silent {
                return Came::Wait;
            }
            let a = &ANSWER[..ANSWER.len().min(self.cut)];
            let n = out.len().min(1400).min(a.len() - at);
            out[..n].copy_from_slice(&a[at..at + n]);
            self.at = Some(at + n);
            if n == 0 { Came::End } else { Came::Bytes(n) }
        }
        fn done(&mut self) {
            self.at = None;
        }
    }

    /// A shell whose forecast has come.
    fn shell() -> Shell {
        let mut s = rp_shell::Shell::new(crate::shell_fonts(), rp_shell::Icons::NONE, true);
        s.tick(1_000);
        s.net_link(true);
        for _ in 0..20 {
            let Some(q) = s.next_ask() else { break };
            let forecast = q.ask == rp_shell::Ask::Forecast;
            s.net_answer(forecast, FORECAST);
        }
        assert!(s.day_hours_wanted().is_some(), "the forecast is in");
        s
    }

    /// Passes until nothing more happens: what they said.
    fn run(
        l: &mut Loader,
        s: &mut Shell,
        (c, start): (&mut Card, u32),
        n: &mut Server,
        from: u64,
    ) -> Vec<Did> {
        let mut scratch = vec![0; 32 * 1024];
        let mut said = Vec::new();
        for k in 0..100u64 {
            let d = l.pass(
                s,
                &mut With {
                    card: Some((&mut *c, start)),
                    net: &mut *n,
                    scratch: &mut scratch,
                    busy: false,
                    now: from + k * 1000,
                },
            );
            if d != Did::Nothing {
                said.push(d);
            }
        }
        said
    }

    #[test]
    fn the_hours_come_once_and_the_card_shows_them_at_the_next_start() {
        for (mut c, start) in [card(), exfat_card()] {
            let (mut l, mut s, mut n) = (Loader::new(), shell(), Server::new());
            let said = run(&mut l, &mut s, (&mut c, start), &mut n, 0);
            assert!(
                matches!(said[..], [Did::Asked, Did::Came(b, _), Did::Kept(true)] if b as usize == ANSWER.len()),
                "{said:?}"
            );
            assert_eq!(n.asked.len(), 1);
            assert!(n.asked[0].starts_with("https://api.open-meteo.com/"));
            // A new start, no network: the card's.
            let (mut l, mut s) = (Loader::new(), shell());
            assert!(l.kept(&mut s, &mut c, start));
            n.up = false;
            assert_eq!(run(&mut l, &mut s, (&mut c, start), &mut n, 0), []);
        }
    }

    #[test]
    fn a_lost_a_silent_and_a_taken_connection_cost_nothing_else() {
        let (mut c, start) = card();
        let (mut l, mut s, mut n) = (Loader::new(), shell(), Server::new());
        n.taken = true;
        assert_eq!(run(&mut l, &mut s, (&mut c, start), &mut n, 0), []);
        n.taken = false;
        n.cut = 5_000;
        let said = run(&mut l, &mut s, (&mut c, start), &mut n, 200_000);
        assert_eq!(said, [Did::Asked, Did::Missed(5_000)]);
        let mut s = shell();
        n.silent = true;
        let said = run(&mut l, &mut s, (&mut c, start), &mut n, 400_000);
        assert_eq!(said, [Did::Asked, Did::Missed(0)]);
        assert!(!Loader::new().kept(&mut s, &mut c, start), "nothing kept");
    }
}
