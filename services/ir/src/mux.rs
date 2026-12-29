//! One channel over the link: where the other device takes objects is asked,
//! that place connected, and each packet sent against a credit the other end
//! gave. Both the end that beams and the end that takes.

use crate::link::{Down, Upper};

/// Where questions about a device's services go.
const ASK: u8 = 0x00;
/// Where this device takes objects.
const TAKES: u8 = 0x05;
/// This end's own places: the question's, the channel's.
const MINE_ASK: u8 = 0x10;
const MINE: u8 = 0x11;
/// The address's bit of a packet about the connection itself.
const ABOUT: u8 = 0x80;
/// About the connection: make it, end it, yes to it.
const CONNECT: u8 = 0x01;
const DISCONNECT: u8 = 0x02;
const YES: u8 = CONNECT | 0x80;
/// The question "the value of this name", whole in one packet.
const VALUE: u8 = 0x84;
/// The names objects are taken under: everyone's, and Windows' own.
const TAKERS: [&[u8]; 2] = [b"OBEX", b"OBEX:IrXfer"];
/// The value asked for.
const PLACE: &[u8] = b"IrDA:TinyTP:LsapSel";
/// Packets the other end may send unasked: what comes is taken at once, so
/// this only spares a packet that would carry nothing but new credit.
const CREDIT: u8 = 8;

/// What runs over the channel: a stream of bytes each way.
pub trait App {
    /// The channel is open; `asked`: by this end.
    fn opened(&mut self, asked: bool);
    /// The next bytes to send into `out`, or 0.
    fn send(&mut self, out: &mut [u8]) -> usize;
    /// Bytes that came, once and in order.
    fn receive(&mut self, bytes: &[u8]);
    /// Whether all is said and the channel may close (the beaming end's).
    fn finished(&self) -> bool;
    /// The channel is gone, or never came to be.
    fn closed(&mut self, why: Closed);
}

/// Why there is no channel any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// By either end, as meant.
    Done,
    /// The other device isn't heard any more.
    Lost,
    /// The other device takes no objects.
    TakesNone,
}

/// How far the beaming end has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Not beaming.
    None,
    /// To connect for the question; wait; ask for the `n`-th name; wait.
    Reach,
    Reached,
    Ask(u8),
    Asked(u8),
    /// The place known: to connect to it; wait.
    Open(u8),
    Opening(u8),
    /// Refused or not there: only the end is left.
    Over,
}

/// The channel.
#[derive(Debug)]
pub struct Mux<A> {
    /// What runs over it.
    pub app: A,
    beams: bool,
    /// This link was asked for by this end, to beam.
    gives: bool,
    step: Step,
    /// The channel's other place, this end's place.
    open: Option<(u8, u8)>,
    /// Packets this end may send; credits the other end is owed.
    may: u16,
    owed: u8,
    /// Owed: a yes to who connected for a question, an answer (to whom, the
    /// place known), a yes to who connected to give objects, a no.
    ask_yes: Option<u8>,
    answer: Option<(u8, bool)>,
    take_yes: Option<u8>,
    no: Option<(u8, u8)>,
    told: bool,
}

impl<A: App> Mux<A> {
    /// Nothing beamed; what comes is taken.
    pub const fn new(app: A) -> Self {
        Self {
            app,
            beams: false,
            gives: false,
            step: Step::None,
            open: None,
            may: 0,
            owed: 0,
            ask_yes: None,
            answer: None,
            take_yes: None,
            no: None,
            told: false,
        }
    }

    /// A link this end makes is to beam over. One made by the other end is
    /// to take, whatever this end wants: of two that beam at each other one
    /// goes first.
    pub const fn beams(&mut self, on: bool) {
        self.beams = on;
    }

    /// Whether the channel is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    fn close(&mut self, why: Closed) {
        self.open = None;
        if !core::mem::replace(&mut self.told, true) {
            self.app.closed(why);
        }
    }

    fn opened(&mut self, theirs: u8, mine: u8, may: u8, asked: bool) {
        self.open = Some((theirs, mine));
        self.may = u16::from(may);
        self.owed = 0;
        self.told = false;
        self.app.opened(asked);
    }

    /// About a connection of ours (`from` its other place, `to` ours).
    fn about(&mut self, from: u8, to: u8, b: &[u8]) {
        let credit = b.get(2).map_or(0, |c| c & 0x7F);
        match (b.first().copied().unwrap_or(0), to) {
            (CONNECT, ASK) => self.ask_yes = Some(from),
            (CONNECT, TAKES) if self.open.is_none() => {
                self.take_yes = Some(from);
                self.may = u16::from(credit);
            }
            (CONNECT, _) => self.no = Some((from, to)),
            (YES, MINE_ASK) if self.step == Step::Reached => self.step = Step::Ask(0),
            (YES, MINE) if self.step == Step::Opening(from) => {
                self.step = Step::None;
                self.opened(from, MINE, credit, true);
            }
            (DISCONNECT, _) => {
                if self.open == Some((from, to)) {
                    self.step = Step::Over;
                    self.close(Closed::Done);
                } else if matches!(to, MINE | MINE_ASK) && self.step != Step::None {
                    self.step = Step::Over;
                    self.close(Closed::TakesNone);
                }
            }
            _ => {}
        }
    }

    /// A question from `from`: whether this device has what it names.
    fn asked(&mut self, from: u8, b: &[u8]) {
        let known = name(b.get(1..).unwrap_or(&[]))
            .and_then(|(class, rest)| Some((class, name(rest)?.0)))
            .is_some_and(|(class, value)| TAKERS.contains(&class) && value == PLACE);
        if b.first() == Some(&VALUE) {
            self.answer = Some((from, known));
        }
    }

    /// The answer to the `n`-th name.
    fn answered(&mut self, n: u8, b: &[u8]) {
        self.step = match b {
            // yes; a list, its first a number: the place
            [VALUE, 0, _, _, _, _, 1, _, _, _, place] if (1..0x70).contains(place) => {
                Step::Open(*place)
            }
            _ if usize::from(n) + 1 < TAKERS.len() => Step::Ask(n + 1),
            _ => {
                self.close(Closed::TakesNone);
                Step::Over
            }
        };
    }
}

/// A name: its length, its letters; and what follows.
fn name(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let (&n, rest) = b.split_first()?;
    rest.split_at_checked(usize::from(n))
}

/// `parts` one after another into `out`.
fn put(out: &mut [u8], parts: &[&[u8]]) -> usize {
    let mut n = 0;
    for p in parts {
        out[n..n + p.len()].copy_from_slice(p);
        n += p.len();
    }
    n
}

impl<A: App> Upper for Mux<A> {
    fn up(&mut self, asked: bool) {
        self.gives = asked && self.beams;
        self.step = if self.gives { Step::Reach } else { Step::None };
        self.open = None;
        self.told = !self.gives;
        (self.ask_yes, self.answer, self.take_yes, self.no) = (None, None, None, None);
    }

    fn next(&mut self, out: &mut [u8]) -> usize {
        if let Some((from, to)) = self.no.take() {
            return put(out, &[&[ABOUT | from, to, DISCONNECT, 1]]);
        }
        if let Some(to) = self.ask_yes.take() {
            return put(out, &[&[ABOUT | to, ASK, YES, 0]]);
        }
        if let Some((to, known)) = self.answer.take() {
            return if known {
                put(out, &[&[to, ASK, VALUE, 0, 0, 1, 0, 1, 1, 0, 0, 0, TAKES]])
            } else {
                put(out, &[&[to, ASK, VALUE, 1]])
            };
        }
        if let Some(to) = self.take_yes.take() {
            let may = self.may as u8;
            self.opened(to, TAKES, may, false);
            return put(out, &[&[ABOUT | to, TAKES, YES, 0, CREDIT]]);
        }
        match self.step {
            Step::Reach => {
                self.step = Step::Reached;
                return put(out, &[&[ABOUT | ASK, MINE_ASK, CONNECT, 0]]);
            }
            Step::Ask(n) => {
                self.step = Step::Asked(n);
                let class = TAKERS[usize::from(n)];
                return put(
                    out,
                    &[
                        &[ASK, MINE_ASK, VALUE, class.len() as u8],
                        class,
                        &[PLACE.len() as u8],
                        PLACE,
                    ],
                );
            }
            Step::Open(place) => {
                self.step = Step::Opening(place);
                return put(out, &[&[ABOUT | place, MINE, CONNECT, 0, CREDIT]]);
            }
            _ => {}
        }
        let Some((theirs, mine)) = self.open else {
            return 0;
        };
        let n = if self.may > 0 {
            self.app.send(&mut out[3..])
        } else {
            0
        };
        if n == 0 && self.owed < CREDIT / 2 {
            return 0;
        }
        self.may -= u16::from(n > 0);
        put(out, &[&[theirs, mine, core::mem::take(&mut self.owed)]]);
        n + 3
    }

    fn input(&mut self, p: &[u8]) {
        let [to, from, rest @ ..] = p else {
            return;
        };
        let from = from & 0x7F;
        if to & ABOUT != 0 {
            self.about(from, to & 0x7F, rest);
        } else if *to == ASK {
            self.asked(from, rest);
        } else if let (MINE_ASK, Step::Asked(n)) = (*to, self.step) {
            self.answered(n, rest);
        } else if self.open == Some((from, *to))
            && let [credit, data @ ..] = rest
        {
            // the top bit says more of the same follows: a stream here
            self.may = self.may.saturating_add(u16::from(credit & 0x7F));
            if !data.is_empty() {
                self.owed = (self.owed + 1).min(0x7F);
                self.app.receive(data);
            }
        }
    }

    fn finished(&self) -> bool {
        self.gives && (self.step == Step::Over || self.open.is_some() && self.app.finished())
    }

    fn down(&mut self, why: Down) {
        self.step = Step::None;
        self.close(match why {
            Down::Ended => Closed::Done,
            Down::Lost => Closed::Lost,
        });
    }
}
