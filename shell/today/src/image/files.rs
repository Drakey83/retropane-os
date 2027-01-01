//! File Explorer's door on the device (ADR-0045): the two cards mounted for
//! each question, the time a question may take, the door's key, and what a
//! tapped file starts. What is let through is [`rp_today::filedoor`]'s, which
//! the PC tests on card images.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_app::door::{Ask, Card as Told, Edit, Part, State, Ticket};
use rp_app::install::Step;
use rp_app::system::{MUSIC, VIDEOS};
use rp_today::cardfiles::{SPACE_ANSWER, Space, numbered, space};
use rp_today::filedoor::{CHANGED, Door, NAME, NOT_OURS, NOT_YET, No, On};
use rp_today::fileedit::{Cards, Edits, Held, Tools};
use rp_today::installs::Installs;

/// The time a question reads the card: half a frame at 60 a second.
const LOOK_TICKS: u32 = 8 * 3250;
/// The time a step of a change works before it answers: the page stands
/// still meanwhile but for its line of words, and Stop is heard as soon as a
/// step ends. (At a question's 8 ms a copy spent its time between steps:
/// 134 KB a second on the X51v, run walk1, 2026-12-30.)
const WORK_TICKS: u32 = 80 * 3250;

/// Whether File Explorer may change a card at all (ADR-0045 rule 12): off,
/// but in a build made to test it (`RP_FILE_WRITES=1`), till the SD card's
/// writing is proven on the X51v.
pub(super) const WRITES: bool = option_env!("RP_FILE_WRITES").is_some();
/// What a copied file goes through at once: whole sectors.
const PIECE: usize = 16 * 1024;

/// A film that was tapped: its card, size and name, till Videos' list has
/// come to it.
type Film = (u8, u64, [u8; NAME], usize);

static DOOR: rt::Global<Door> = rt::Global::new(Door::new());
/// Each card's change count, and its space as counted so far.
/// Which card in each slot this is, since the start: up by one as one leaves
/// or comes, so that no ticket outlives it.
static MOUNTS: rt::Global<[u32; 2]> = rt::Global::new([0; 2]);
static CARDS: rt::Global<[(u32, Space); 2]> = rt::Global::new([(1, Space::NEW); 2]);
static EDITS: rt::Global<Edits> = rt::Global::new(Edits::new());
/// When each listing began, and a change: what it took is said at its end.
static BEGAN: rt::Global<[u32; 3]> = rt::Global::new([0; 3]);
static FILM: rt::Global<Option<Film>> = rt::Global::new(None);

/// Whether the door still has no key.
pub(super) fn keyless() -> bool {
    DOOR.with(|d| !d.ready())
}

/// The door's key, from the device's random numbers, `now` ms after the
/// start (said: how long File Explorer could have had to wait for it).
pub(super) fn give_key(key: [u8; 32], now: u32) {
    DOOR.with(|d| d.give_key(key));
    let _ = rp_logln!(RunLog, "files: the door has its key at {now} ms");
}

/// How many refusals the log takes in one start: a program gone wrong, or a
/// hostile card, fills no log with them.
const REFUSALS: u32 = 20;
static SAID: rt::Global<u32> = rt::Global::new(0);

/// Whether one more refusal may be said.
pub(super) fn may_say() -> bool {
    SAID.with(|n| {
        *n = n.saturating_add(1);
        if *n == REFUSALS {
            let _ = rp_logln!(RunLog, "files: refusals after this one aren't said");
        }
        *n <= REFUSALS
    })
}

/// Another app's question for the door, refused in the shell, said.
pub(super) fn strays(shell: &mut rp_shell::Shell) {
    let n = shell.strays();
    if n > 0 && may_say() {
        let _ = rp_logln!(
            RunLog,
            "files: {n} questions refused, app {:?} may not ask them",
            shell.open_app()
        );
    }
}

/// The app open now: a handed file is let go once its app has closed.
pub(super) fn open_now(open: Option<u8>) {
    DOOR.with(|d| d.open_now(open));
}

/// Card `k` left or came back, or the PC had it: every ticket for it is void.
pub(super) fn card_moved(k: u8) {
    MOUNTS.with(|m| {
        if let Some(m) = m.get_mut(usize::from(k)) {
            *m = m.wrapping_add(1);
        }
    });
    card_changed(k);
}

/// [`rp_today::filedoor::On::serial`] of the volume `serial` in slot `k`.
fn mounted(k: u8, serial: u32) -> u64 {
    let nth = MOUNTS.with(|m| m.get(usize::from(k)).copied().unwrap_or(0));
    rp_today::filedoor::mount(serial, nth)
}

/// Something on card `k` was changed.
pub(super) fn card_changed(k: u8) {
    DOOR.with(Door::stop);
    CARDS.with(|c| {
        if let Some(c) = c.get_mut(usize::from(k)) {
            *c = (c.0.wrapping_add(1), Space::NEW);
        }
    });
}

/// What the loop does with an answer.
pub(super) enum Said {
    /// Its bytes are in the buffer.
    Bytes(usize),
    /// Song `n` of the player's list is to start, then Music opened.
    Song(usize),
}

type Slot = Option<(Card, u32)>;

/// The slot card `k` is in.
fn slot<'s>(k: u8, sd: &'s mut Slot, cf: &'s mut Slot) -> Result<&'s mut (Card, u32), No> {
    match k {
        0 => sd,
        1 => cf,
        _ => return Err(NOT_OURS),
    }
    .as_mut()
    .ok_or(CHANGED)
}

/// Card `k` mounted for `f`.
fn on<T>(
    k: u8,
    (sd, cf): (&mut Slot, &mut Slot),
    f: impl FnOnce(&mut On<'_, &mut Card>) -> Result<T, No>,
) -> Result<T, No> {
    let (c, start) = slot(k, sd, cf)?;
    let bad = |_| "the card not readable";
    let serial = AnyVolume::serial(&mut *c, *start).map_err(bad)?;
    AnyVolume::with(&mut *c, *start, |vol| {
        f(&mut On {
            card: k,
            serial: mounted(k, serial),
            vol,
        })
    })
    .map_err(bad)?
}

/// File Explorer's question `words`.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn asked(
    words: &[u8],
    sd: &mut Slot,
    cf: &mut Slot,
    out: &mut [u8],
) -> Result<Said, No> {
    let ask = Ask::of(words).ok_or("not an ask")?;
    rp_hal_x51v::cardsink::settle_sd();
    if cf.is_none() {
        *cf = take_cf_card();
    }
    let t = rt::ticks();
    let mut time = || rt::ticks().wrapping_sub(t) < LOOK_TICKS;
    DOOR.with(|door| {
        if !door.ready() {
            return Err(NOT_YET);
        }
        let n = match ask {
            Ask::Cards => cards(door, sd, cf, out, &mut time)?,
            Ask::List(p, t) => {
                let from = rt::ticks();
                let k = t.card();
                began(usize::from(p));
                let n = on(k, (sd, cf), |on| {
                    door.list(on, p, &t)?;
                    door.more(on, p, out, &mut time)
                })?;
                // (its first rows, to hold against Windows Mobile's)
                let _ = rp_logln!(
                    RunLog,
                    "files: a folder of card {k}: its first {n} bytes in {} us",
                    rt::ticks().wrapping_sub(from) * 4 / 13
                );
                whole(p, out);
                n
            }
            Ask::More(p) => {
                let k = door.going(p).ok_or(CHANGED)?;
                let n = on(k, (sd, cf), |on| door.more(on, p, out, &mut time))?;
                whole(p, out);
                n
            }
            Ask::Count(t) => {
                let (n, more) = on(t.card(), (sd, cf), |on| door.count(on, &t, &mut time))?;
                let out = out.first_chunk_mut::<5>().ok_or("no room")?;
                let [a, b, c, d] = n.to_le_bytes();
                *out = [u8::from(more), a, b, c, d];
                out.len()
            }
            Ask::Open(t) => return open(door, &t, sd, cf, out),
            Ask::Desk(t) => {
                send(door, &t, sd, cf)?;
                0
            }
        };
        Ok(Said::Bytes(n))
    })
}

/// Clock `k` of [`BEGAN`] started.
fn began(k: usize) {
    BEGAN.with(|b| {
        if let Some(b) = b.get_mut(k) {
            *b = rt::ticks();
        }
    });
}

/// How long since [`began`], in milliseconds.
fn since(k: usize) -> u32 {
    BEGAN.with(|b| rt::ticks().wrapping_sub(b.get(k).copied().unwrap_or(0))) / (rt::TICK_HZ / 1000)
}

/// Listing `p`'s end said, if `out` (its answer) is the last of it: held
/// against Windows Mobile's (files-rule0, "To be measured").
fn whole(p: u8, out: &[u8]) {
    if out.first() == Some(&0) {
        let ms = since(usize::from(p));
        let _ = rp_logln!(RunLog, "files: listing {p} whole in {ms} ms");
    }
}

/// Both cards: what is in each slot, its root's ticket, and its free space
/// counted on.
fn cards(
    door: &Door,
    sd: &mut Slot,
    cf: &mut Slot,
    out: &mut [u8],
    time: &mut dyn FnMut() -> bool,
) -> Result<usize, No> {
    let mut all = [None; 2];
    for (k, all) in all.iter_mut().enumerate() {
        let k = k as u8;
        let kept = CARDS.with(|c| c[usize::from(k)]);
        let mut told = Told {
            state: State::Out,
            change: kept.0,
            total: 0,
            free: None,
            root: Ticket([0; rp_app::door::TICKET]),
        };
        if slot(k, sd, cf).is_ok() {
            told.state = State::Unreadable;
            if let Ok(serial) = on(k, (&mut *sd, &mut *cf), |on| Ok(on.serial)) {
                told.state = State::In;
                told.root = door.root(k, serial)?;
                let (c, start) = slot(k, sd, cf)?;
                let mut s = kept.1;
                let mut b = [0; SPACE_ANSWER];
                while space(&mut *c, *start, &mut s, false, &mut b).is_ok() {
                    let word = |at: usize| {
                        let mut w = [0; 8];
                        w.copy_from_slice(&b[at..at + 8]);
                        u64::from_le_bytes(w)
                    };
                    told.total = word(0);
                    if b[16] == 1 {
                        told.free = Some(word(8));
                    }
                    if told.free.is_some() || !time() {
                        break;
                    }
                }
                CARDS.with(|c| c[usize::from(k)].1 = s);
            }
        }
        *all = Some(told);
    }
    let [Some(a), Some(b)] = all else {
        return Err("no room");
    };
    rp_app::door::put_cards(&[a, b], out).ok_or("no room")
}

/// The volume number of card `k`, as it is on the card.
fn volume(k: u8, sd: &mut Slot, cf: &mut Slot) -> Result<u32, No> {
    let (c, start) = slot(k, sd, cf)?;
    AnyVolume::serial(&mut *c, *start).map_err(|_| "the card not readable")
}

/// The program or file `t` opens sent to the desktop (ADR-0045 rule 20).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn send(door: &Door, t: &Ticket, sd: &mut Slot, cf: &mut Slot) -> Result<(), No> {
    use rp_today::sent::Rec;
    let k = t.card();
    let (mut n, mut name) = (rp_fat::node::Node::default(), [0; NAME]);
    let len = on(k, (&mut *sd, &mut *cf), |on| {
        door.file(on, t, &mut n, &mut name)
    })?;
    let r = if rp_today::filedoor::is_exe(&name[..len]) {
        let number = games::number_of((k, &name[..len], n.first_cluster), sd, cf);
        Rec::program(number.ok_or("no program")?)
    } else {
        let (under, app, len) = on(k, (&mut *sd, &mut *cf), |on| {
            door.sent(on, t, &mut n, &mut name)
        })?;
        let serial = volume(k, sd, cf)?;
        Rec::file((k, serial), (under, n.loc), app, &name[..len]).ok_or("too long a name")?
    };
    games::send(r, sd)
}

/// The file with icon `number` on the desktop opened, as a tap on it in File
/// Explorer would.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn open_sent(
    number: u32,
    sd: &mut Slot,
    cf: &mut Slot,
    out: &mut [u8],
) -> Result<Said, No> {
    rp_hal_x51v::cardsink::settle_sd();
    if cf.is_none() {
        *cf = take_cf_card();
    }
    let r = games::sent(number, sd).ok_or(CHANGED)?;
    if volume(r.card, sd, cf)? != r.serial {
        return Err(CHANGED);
    }
    DOOR.with(|door| {
        if !door.ready() {
            return Err(NOT_YET);
        }
        let mut n = rp_fat::node::Node::default();
        let t = on(r.card, (&mut *sd, &mut *cf), |on| {
            door.again(on, (r.under, r.loc), r.name(), &mut n)
        })?;
        open(door, &t, sd, cf, out)
    })
}

/// The file `t` opens given to its app: that app's number, or the song the
/// player is to start.
fn open(
    door: &mut Door,
    t: &Ticket,
    sd: &mut Slot,
    cf: &mut Slot,
    out: &mut [u8],
) -> Result<Said, No> {
    let k = t.card();
    // (an old program: started as its row on the Games page starts it)
    // (here once: given back, the name was on the stack four times)
    let (mut n, mut name) = (rp_fat::node::Node::default(), [0; NAME]);
    let len = on(k, (&mut *sd, &mut *cf), |on| {
        door.file(on, t, &mut n, &mut name)
    })?;
    if rp_today::filedoor::is_exe(&name[..len]) {
        let number = games::number_of((k, &name[..len], n.first_cluster), sd, cf);
        let _ = rp_logln!(RunLog, "files: a program tapped: {number:08x?}");
        let out = out.first_chunk_mut::<4>().ok_or("no room")?;
        *out = number.ok_or("no program")?.to_le_bytes();
        return Ok(Said::Bytes(4));
    }
    let said = on(k, (sd, cf), |on| {
        let (app, len) = door.hand(on, t, &mut n, &mut name)?;
        if app == MUSIC {
            // (the player reads the SD card's list, and no other)
            let song = (k == 0)
                .then(|| numbered(on.vol, b"mus", &name[..len], n.size))
                .flatten();
            let _ = rp_logln!(RunLog, "files: handed to Music, its number {song:?}");
            return song.map(Said::Song).ok_or("not in Music");
        }
        if app == VIDEOS {
            FILM.with(|f| *f = Some((k, n.size, name, len)));
        }
        let _ = rp_logln!(
            RunLog,
            "files: handed to {}",
            rp_app::system::APPS[usize::from(app)]
        );
        *out.first_mut().ok_or("no room")? = app;
        Ok(Said::Bytes(1))
    })?;
    Ok(said)
}

/// A question about the file handed to the open app (`app`), if `what` is
/// one: its line, or a piece of it.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn handed(
    app: Option<u8>,
    (what, words): (&[u8], &[u8]),
    sd: &mut Slot,
    cf: &mut Slot,
    out: &mut [u8],
) -> Option<Result<usize, No>> {
    let (kind, from) = rp_app::door::handed_ask(what, words)?;
    rp_hal_x51v::cardsink::settle_sd();
    Some(DOOR.with(|door| {
        let k = app.and_then(|a| door.handed(a)).ok_or("no such file")?;
        on(k, (sd, cf), |on| match from {
            None => door.handed_name(on, kind, out),
            Some(at) => rp_today::cardread::with(|s| door.handed_piece(on, (kind, at), out, s)),
        })
    }))
}

/// The film an unattended test plays (`RP_TODAY_AUTO_FILM=<name>:<bytes>`, on
/// the SD card; with `RP_TODAY_AUTO_APP` for Videos): as if tapped in File
/// Explorer, so the film's share of the processor is read with nobody there.
///
/// Rule 0: the usual way records touches and plays them back, which hang on
/// where a row of the list lies; ours asks for the film by its name and size.
pub(super) fn tap_film(said: &str) {
    let Some((name, size)) = said.rsplit_once(':') else {
        return;
    };
    let mut to = [0; NAME];
    if let (Some(t), Ok(size)) = (to.get_mut(..name.len()), size.parse()) {
        t.copy_from_slice(name.as_bytes());
        FILM.with(|f| *f = Some((0, size, to, name.len())));
        let _ = rp_logln!(RunLog, "auto: the film {name}, {size} bytes, as if tapped");
    }
}

/// Whether Videos still waits for the film that was tapped.
pub(super) fn film_waits() -> bool {
    FILM.with(|f| f.is_some())
}

/// The film that was tapped, once `films` has it: its number, told once.
/// `whole`: the list has all there is, so one not in it is let go.
pub(super) fn film(films: &rp_player::films::Films, whole: bool) -> Option<u8> {
    FILM.with(|f| {
        let (k, size, name, len) = f.as_ref()?;
        let n = films.numbered(*k, &name[..*len], *size);
        if n.is_some() || whole {
            *f = None;
        }
        let _ = rp_logln!(
            RunLog,
            "files: the film tapped is number {n:?} of Videos' list"
        );
        n.and_then(|n| u8::try_from(n).ok())
    })
}

/// `f` with card `k` mounted (`None`: it can't be), its volume in this
/// function's own frame alone.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn held<'b>(k: u8, s: &'b mut Slot, f: &mut dyn FnMut(Held<'_, &'b mut Card>)) {
    if let Some((c, start)) = s
        && let Ok(serial) = AnyVolume::serial(&mut *c, *start)
        && AnyVolume::with(c, *start, |vol| f(Some((mounted(k, serial), vol)))).is_ok()
    {
        return;
    }
    f(None);
}

/// The step `words` of a change (`said`: the owner's
/// answer to the shell's question; `now`: the clock). What it
/// changed is told to everything that keeps a list of a card: the answer's
/// second part.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn edited(
    words: &[u8],
    (said, now): (Option<bool>, rp_fat::node::Stamp),
    (sd, cf): (&mut Slot, &mut Slot),
    out: &mut [u8],
    room: &mut [u8],
) -> (Result<usize, No>, [bool; 2]) {
    if !WRITES {
        return (Err("writing is off"), [false; 2]);
    }
    let Some(ask) = Edit::of(words) else {
        return (Err("not an ask"), [false; 2]);
    };
    if ask == Edit::Step && said.is_none() && question().is_some() {
        // (still being read: no card is looked at for it)
        let far = rp_app::door::Far {
            part: Part::Asking,
            ..Default::default()
        };
        return (far.put(out).ok_or("no room"), [false; 2]);
    }
    rp_hal_x51v::cardsink::settle_sd();
    if cf.is_none() {
        *cf = take_cf_card();
    }
    let t = rt::ticks();
    let mut time = || rt::ticks().wrapping_sub(t) < WORK_TICKS;
    let (buf, scratch) = room.split_at_mut(PIECE);
    let tools = &mut Tools {
        time: &mut time,
        buf,
        scratch: &mut scratch[..rp_today::cardfiles::SCRATCH],
        fresh: &mut forget_sectors,
        now: Some(now),
    };
    let mut did = (Err("not asked"), [false; 2]);
    // (called once each: the CF card's slot goes in whole, for as long as the
    // SD card's)
    let mut cf = Some(cf);
    held(0, sd, &mut |mut sd| {
        let Some(cf) = cf.take() else { return };
        held(1, cf, &mut |cf| {
            let sd = sd.as_mut().map(|(serial, vol)| (*serial, &mut **vol));
            let on = [sd, cf];
            did = edited_on(&mut Cards { on }, ask, said, tools, out);
        });
    });
    did
}

/// [`edited`], the cards there are mounted.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
fn edited_on(
    cards: &mut Cards<'_, &mut Card>,
    ask: Edit,
    said: Option<bool>,
    tools: &mut Tools<'_>,
    out: &mut [u8],
) -> (Result<usize, No>, [bool; 2]) {
    EDITS.with(|edits| {
        let was = edits.busy();
        if !was {
            began(2);
        }
        let r = DOOR.with(|door| {
            if !door.ready() {
                return Err(NOT_YET);
            }
            edits.asked(door, cards, ask, said, tools)
        });
        // (told once it has ended, well or not)
        let ended = !edits.busy() && (was || matches!(ask, Edit::Go(_)));
        if ended {
            let _ = rp_logln!(
                RunLog,
                "files: a {} ended: {}, {} bytes in {} ms",
                edits.what(),
                r.as_ref().map_or_else(|e| *e, |_| "done"),
                r.as_ref().map_or(0, |f| f.total),
                since(2)
            );
        }
        let touched = if ended { edits.touched() } else { [false; 2] };
        let r = r.and_then(|far| far.put(out).ok_or("no room"));
        (r, touched)
    })
}

/// An old program being put on the SD card (ADR-0043 rule 11).
static INSTALLS: rt::Global<Installs> = rt::Global::new(Installs::new());

/// Whether an install is left with no Installer to go on with it.
pub(super) fn install_left(open: Option<u8>) -> bool {
    open != Some(rp_app::system::INSTALLER) && INSTALLS.with(|i| i.busy())
}

/// The install's step `body`; its answer into `out`. Whether what the card
/// holds is another now, for good: the answer's second part.
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn installed(
    body: &[u8],
    now: rp_fat::node::Stamp,
    said: Option<bool>,
    sd: &mut Slot,
    out: &mut [u8; 5],
    room: &mut [u8],
) -> (Result<usize, No>, bool) {
    let Some(step) = Step::of(body) else {
        return (Err("not an ask"), false);
    };
    rp_hal_x51v::cardsink::settle_sd();
    let t = rt::ticks();
    let mut time = || rt::ticks().wrapping_sub(t) < LOOK_TICKS;
    let (buf, scratch) = room.split_at_mut(PIECE);
    let mut path = [0u8; 400];
    if matches!(step, Step::New { .. }) || said == Some(true) {
        began(2);
    }
    let (r, busy) = INSTALLS.with(|i| {
        let was = i.busy();
        let r = on(0, (sd, &mut None), |on| {
            let mut t = Tools {
                time: &mut time,
                buf,
                scratch: &mut scratch[..rp_today::cardfiles::SCRATCH],
                fresh: &mut forget_sectors,
                now: Some(now),
            };
            if let Step::Remove(name) = step {
                let r = i.remove(on.serial, on.vol, name, said, &mut t);
                return r.map(|how| (how, ""));
            }
            i.step(on.serial, on.vol, step, &mut t, &mut path)
        });
        (r, (was, i.busy()))
    });
    let ended = busy == (true, false);
    if ended || r.is_err() {
        let _ = rp_logln!(
            RunLog,
            "files: an install: {}, {} ms after it began",
            match (&r, step) {
                (Err(e), _) => e,
                (_, Step::Undo) => "taken back",
                (_, Step::Remove(_)) => "removed",
                _ => "done",
            },
            since(2)
        );
    }
    let r = r.map(|(how, path)| {
        out[0] = how;
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        if name.is_empty() {
            return 1;
        }
        let row = rp_today::programs::Row {
            card: 0,
            port: false,
            dir: dir.as_bytes(),
            name: name.as_bytes(),
            copy: 0,
        };
        out[1..].copy_from_slice(&row.number().to_le_bytes());
        5
    });
    (r, ended)
}

fn doomed(q: &rp_today::fileedit::Question) -> rp_shell::delete_ask::Doomed {
    rp_shell::delete_ask::Doomed {
        name: q.name,
        items: q.items,
        files: q.files,
        folders: q.folders,
        bytes: q.bytes,
    }
}

/// The shell's question, while one is up.
pub(super) fn question() -> Option<rp_shell::delete_ask::Doomed> {
    EDITS.with(|e| e.question().map(doomed))
}

/// The same for a program that is to be taken off the card.
pub(super) fn gone_question() -> Option<rp_shell::delete_ask::Doomed> {
    INSTALLS.with(|i| i.question().map(doomed))
}

/// Whether a change is left with no File Explorer to go on with it.
pub(super) fn left(open: Option<u8>) -> bool {
    WRITES
        && open != Some(rp_app::system::FILES)
        && EDITS.with(|e| {
            e.let_go();
            e.busy()
        })
}

/// The next step of taking back what is [`left`].
pub(super) fn take_back() -> rp_app::Text<64> {
    let undoing = EDITS.with(|e| e.part() == Part::Undoing);
    if undoing { Edit::Step } else { Edit::Stop }.words()
}
