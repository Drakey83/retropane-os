//! What a beam carries: one file given (OBEX's Put), or one taken by the
//! same server Bluetooth's file sharing uses, which asks the user first.
//!
//! Rule 0. Dell's beams through Windows Mobile's file queue: the object is
//! copied into packets in memory. Here a packet is only its few header
//! bytes; the file's own go from where it lies into the frame that leaves.

use crate::mux::{App, Closed};
use rp_bt::obex::{Event, Files, Name, Out, Profile, Server, hdr, op, rsp};

/// What is given: a file, or a contact written as one.
pub trait Source {
    /// Its length.
    fn len(&self) -> u32;
    /// Whether there is nothing in it.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Its bytes from `at` into `out`: how many (0: it can't be read).
    fn read(&mut self, at: u32, out: &mut [u8]) -> usize;
}

impl Source for &[u8] {
    fn len(&self) -> u32 {
        <[u8]>::len(self) as u32
    }
    fn read(&mut self, at: u32, out: &mut [u8]) -> usize {
        let from = &self[(at as usize).min(<[u8]>::len(self))..];
        let n = from.len().min(out.len());
        out[..n].copy_from_slice(&from[..n]);
        n
    }
}

/// How the giving went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// The other device has it whole.
    Given,
    /// It said no, or its owner did.
    Refused,
    /// It ended before that.
    Broken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Connect,
    Put,
    Bye,
}

/// The longest name's header, and a Put's others.
const HEAD: usize = 540;

/// A file being given.
#[derive(Debug)]
pub struct Push<S> {
    what: S,
    name: Name,
    /// The request being made or answered.
    ask: Ask,
    /// Its answer is waited for.
    waiting: bool,
    /// The request's first bytes, and the file's bytes that follow them.
    head: [u8; HEAD],
    head_len: usize,
    head_at: usize,
    body: u32,
    /// The file's bytes given so far.
    at: u32,
    /// The longest request the other end takes.
    max: usize,
    /// Its answer so far: the first bytes, how many came.
    back: [u8; 7],
    back_n: usize,
    told: Option<Told>,
    over: bool,
}

impl<S: Source> Push<S> {
    /// `what`, to be called `name` there.
    pub fn new(name: Name, what: S) -> Self {
        let mut p = Self {
            what,
            name,
            ask: Ask::Connect,
            waiting: false,
            head: [0; HEAD],
            head_len: 0,
            head_at: 0,
            body: 0,
            at: 0,
            max: 255,
            back: [0; 7],
            back_n: 0,
            told: None,
            over: false,
        };
        p.begin();
        p
    }

    /// From the start again (the link broke, or another device is beamed).
    pub fn begin(&mut self) {
        (self.at, self.told, self.over) = (0, None, false);
        self.max = 255;
        self.request(Ask::Connect);
    }

    /// How it went, once known.
    #[must_use]
    pub const fn told(&self) -> Option<Told> {
        self.told
    }

    /// The bytes given, of how many.
    #[must_use]
    pub fn progress(&self) -> (u32, u32) {
        (self.at, self.what.len())
    }

    fn request(&mut self, ask: Ask) {
        self.ask = ask;
        (self.waiting, self.head_at, self.back_n, self.body) = (false, 0, 0, 0);
        let left = self.what.len() - self.at;
        self.head_len = match ask {
            // the version, no flags, the longest answer taken
            Ask::Connect => Out::new(&mut self.head, op::CONNECT)
                .raw(&[0x10, 0, 1, 0])
                .done()
                .len(),
            Ask::Bye => Out::new(&mut self.head, op::DISCONNECT).done().len(),
            Ask::Put => {
                let mut wide = [0u8; HEAD - 16];
                let named = if self.at == 0 {
                    self.name.to_utf16(&mut wide)
                } else {
                    None
                };
                let mut o = Out::new(&mut self.head, op::PUT);
                if let Some(n) = named {
                    // a peer with small packets hears a long name's start
                    let fits = (self.max - 64) & !1;
                    let n = if n > fits {
                        wide[fits - 2..fits].fill(0);
                        fits
                    } else {
                        n
                    };
                    o.bytes(hdr::NAME, &wide[..n]);
                }
                if self.at == 0 {
                    o.four(hdr::LENGTH, left);
                }
                let n = o.done().len();
                let body = left.min((self.max - n - 3) as u32);
                let last = body == left;
                let total = (n + 3) as u32 + body;
                let long = (body + 3) as u16;
                self.head[0] = op::PUT | if last { 0x80 } else { 0 };
                self.head[1..3].copy_from_slice(&(total as u16).to_be_bytes());
                self.head[n] = if last { hdr::END_OF_BODY } else { hdr::BODY };
                self.head[n + 1..n + 3].copy_from_slice(&long.to_be_bytes());
                self.body = body;
                n + 3
            }
        };
    }

    fn tell(&mut self, t: Told) {
        self.told.get_or_insert(t);
    }

    fn answered(&mut self) {
        let code = self.back[0];
        match (self.ask, code) {
            (Ask::Connect, rsp::OK) => {
                let max = usize::from(u16::from_be_bytes([self.back[5], self.back[6]]));
                self.max = max.clamp(255, 8192);
                self.request(Ask::Put);
            }
            (Ask::Put, rsp::CONTINUE) if self.at < self.what.len() => self.request(Ask::Put),
            (Ask::Put, rsp::OK) if self.at == self.what.len() => {
                self.tell(Told::Given);
                self.request(Ask::Bye);
            }
            (Ask::Bye, _) => self.over = true,
            _ => {
                self.tell(Told::Refused);
                self.request(Ask::Bye);
            }
        }
    }
}

impl<S: Source> App for Push<S> {
    fn opened(&mut self, _asked: bool) {
        self.begin();
    }

    fn send(&mut self, out: &mut [u8]) -> usize {
        if self.waiting || self.over {
            return 0;
        }
        let n = (self.head_len - self.head_at).min(out.len());
        out[..n].copy_from_slice(&self.head[self.head_at..self.head_at + n]);
        self.head_at += n;
        let room = (out.len() - n).min(self.body as usize);
        let k = if room > 0 {
            self.what.read(self.at, &mut out[n..n + room]).min(room)
        } else {
            0
        };
        if room > 0 && k == 0 {
            // it can't be read any more: the packet can't be finished
            self.tell(Told::Broken);
            self.over = true;
            return 0;
        }
        self.at += k as u32;
        self.body -= k as u32;
        self.waiting = self.head_at == self.head_len && self.body == 0;
        n + k
    }

    fn receive(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if let Some(to) = self.back.get_mut(self.back_n) {
                *to = b;
            }
            self.back_n += 1;
            let long = usize::from(u16::from_be_bytes([self.back[1], self.back[2]])).max(3);
            if self.back_n >= 3 && self.back_n == long {
                self.answered();
            }
        }
    }

    fn finished(&self) -> bool {
        self.over
    }

    fn closed(&mut self, _why: Closed) {
        self.tell(Told::Broken);
        self.over = true;
    }
}

/// Both ways over one port: what this device gives when it asked for the
/// link, the server when the other did.
pub struct Beam<'a, S, F> {
    /// What is given, if anything.
    pub push: Option<Push<S>>,
    server: &'a mut Server,
    /// Where what is taken goes.
    pub files: F,
    gives: bool,
    /// The server's answer on its way: a push's are a few bytes.
    out: [u8; 64],
    out_len: usize,
    out_at: usize,
    /// What the server had to say, until it is taken.
    pub event: Option<Event>,
    /// Why the last channel closed, until it is taken.
    pub closed: Option<Closed>,
}

impl<'a, S: Source, F: Files> Beam<'a, S, F> {
    /// Takes into `files` by `server`; gives nothing yet.
    pub const fn new(server: &'a mut Server, files: F) -> Self {
        Self {
            push: None,
            server,
            files,
            gives: false,
            out: [0; 64],
            out_len: 0,
            out_at: 0,
            event: None,
            closed: None,
        }
    }

    /// The owner's answer to a file offered.
    pub fn decide(&mut self, yes: bool) {
        let (out, len) = (&mut self.out, &mut self.out_len);
        // nothing said (the user is being asked) is nothing sent
        (self.out_at, *len) = (0, 0);
        let event = self
            .server
            .decide(yes, &mut self.files, &mut |b| *len = keep(out, b));
        self.event = event.or(self.event);
    }
}

/// `b` into `out`; what doesn't fit is no answer a push has.
fn keep(out: &mut [u8; 64], b: &[u8]) -> usize {
    out.get_mut(..b.len()).map_or(0, |o| {
        o.copy_from_slice(b);
        b.len()
    })
}

impl<S: Source, F: Files> App for Beam<'_, S, F> {
    fn opened(&mut self, asked: bool) {
        self.gives = asked;
        (self.out_len, self.out_at, self.closed) = (0, 0, None);
        if !asked {
            // light carries no proof of who sends: a push only, asked first
            self.server.reset(Profile::Push, false, 1);
        } else if let Some(p) = &mut self.push {
            p.opened(true);
        }
    }

    fn send(&mut self, out: &mut [u8]) -> usize {
        if self.gives {
            return self.push.as_mut().map_or(0, |p| p.send(out));
        }
        let n = (self.out_len - self.out_at).min(out.len());
        out[..n].copy_from_slice(&self.out[self.out_at..self.out_at + n]);
        self.out_at += n;
        n
    }

    fn receive(&mut self, bytes: &[u8]) {
        if self.gives {
            if let Some(p) = &mut self.push {
                p.receive(bytes);
            }
            return;
        }
        let (out, len) = (&mut self.out, &mut self.out_len);
        // nothing said (the user is being asked) is nothing sent
        (self.out_at, *len) = (0, 0);
        // a peer that breaks the protocol hears no more answers and gives up
        if let Ok(Some(e)) = self
            .server
            .input(bytes, &mut self.files, &mut |b| *len = keep(out, b))
        {
            self.event = Some(e);
        }
    }

    fn finished(&self) -> bool {
        self.gives && self.push.as_ref().is_none_or(App::finished)
    }

    fn closed(&mut self, why: Closed) {
        if self.gives {
            if let Some(p) = &mut self.push {
                p.closed(why);
            }
        } else {
            self.server.closed(&mut self.files);
        }
        self.closed = Some(why);
    }
}
