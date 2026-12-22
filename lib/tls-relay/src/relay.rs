//! A connection worked on one thread for another: the caller's side
//! ([`End`]) only moves bytes, so it never waits for a signature or a key;
//! the worker (`rp_tls::relay::serve`, or TLS's program) does the
//! arithmetic in its own time.
//!
//! What others do: a browser gives TLS a thread and passes whole sockets
//! to it; WinINet did the handshake on the caller's thread, which stood
//! still meanwhile. Ours passes bytes through four short fixed queues, each
//! piece moved under a lock held for a packet's copy at most.

/// Why a connection ended.
// (numbered from 1: no fault is then 0, and the relay that holds one is zeroed
// RAM, not 15 KB of the image)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    /// The server couldn't prove its name (its certificate, its signer or
    /// its dates; the dates need the clock right).
    Untrusted = 1,
    /// Anything else: a bad record, no suite in common, no room.
    Broken = 2,
}

/// The longest host name kept (a DNS name's own limit is 253).
pub const HOST: usize = 254;

/// A queue of bytes, its front at `at`.
struct Queue<const N: usize> {
    b: [u8; N],
    at: usize,
    n: usize,
}

impl<const N: usize> Queue<N> {
    const fn new() -> Self {
        Self {
            b: [0; N],
            at: 0,
            n: 0,
        }
    }
    const fn room(&self) -> usize {
        N - self.n
    }
    /// As much of `d` as fits.
    fn put(&mut self, d: &[u8]) -> usize {
        let k = d.len().min(self.room());
        let end = (self.at + self.n) % N;
        let a = k.min(N - end);
        self.b[end..end + a].copy_from_slice(&d[..a]);
        self.b[..k - a].copy_from_slice(&d[a..k]);
        self.n += k;
        k
    }
    fn take(&mut self, out: &mut [u8]) -> usize {
        let k = out.len().min(self.n);
        let a = k.min(N - self.at);
        out[..a].copy_from_slice(&self.b[self.at..self.at + a]);
        out[a..k].copy_from_slice(&self.b[..k - a]);
        self.at = (self.at + k) % N;
        self.n -= k;
        k
    }
    const fn clear(&mut self) {
        (self.at, self.n) = (0, 0);
    }
}

/// What the two sides share.
pub struct Relay {
    /// The connection asked for (0: none yet) and whether it is wanted.
    turn: u32,
    wanted: bool,
    host: [u8; HOST],
    host_n: usize,
    seed: [u8; 32],
    /// From the wire, to the wire, plain bytes out, plain bytes in.
    from: Queue<4_096>,
    to: Queue<2_048>,
    out: Queue<8_192>,
    ask: Queue<600>,
    up: bool,
    over: Option<Fault>,
}

impl Relay {
    /// No connection.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            turn: 0,
            wanted: false,
            host: [0; HOST],
            host_n: 0,
            seed: [0; 32],
            from: Queue::new(),
            to: Queue::new(),
            out: Queue::new(),
            ask: Queue::new(),
            up: false,
            over: None,
        }
    }

    /// Whether a connection is asked for and not over.
    #[must_use]
    pub const fn asked(&self) -> bool {
        self.wanted && self.over.is_none()
    }

    /// Whether the server has proved itself.
    #[must_use]
    pub const fn up(&self) -> bool {
        self.up
    }

    /// Why the connection asked for ended, if it has.
    #[must_use]
    pub const fn over(&self) -> Option<Fault> {
        self.over
    }

    /// The connection asked for given up as `f`: its worker can't work it
    /// (TLS's program missing or broken, os-slim F6).
    pub const fn give_up(&mut self, f: Fault) {
        if self.asked() {
            self.over = Some(f);
        }
    }

    /// The last connection dropped, its bytes and its secrets with it.
    fn clear(&mut self) {
        self.turn = self.turn.wrapping_add(1);
        self.wanted = false;
        self.from.clear();
        self.to.clear();
        self.out.clear();
        self.ask.clear();
        (self.up, self.over, self.seed) = (false, None, [0; 32]);
    }
}

impl Default for Relay {
    fn default() -> Self {
        Self::new()
    }
}

/// How the two sides reach the [`Relay`] they share.
pub trait Share {
    /// `f` with it, the other side kept out meanwhile.
    fn with<R>(&self, f: impl FnOnce(&mut Relay) -> R) -> R;
    /// The worker woken: there is something for it.
    fn wake(&self);
}

/// The worker's view of the relay, one operation at a time, each its own
/// short hold of it: all [`serve`] needs, so the worker can run where the
/// relay's memory isn't (os-slim F6: TLS as a program of its own, each
/// operation a request its thread answers). Every [`Share`] is one.
pub trait Desk {
    /// The connection asked for now, if one is: its turn, its host name
    /// (into `host`, its length) and its seed (taken from the relay).
    fn asked(&self, host: &mut [u8; HOST]) -> Option<(u32, usize, [u8; 32])>;
    /// As much of `d` as fits queued to the wire, the server's proof
    /// (`up`) said; `None`: the connection asked for is another now.
    fn wire_out(&self, turn: u32, up: bool, d: &[u8]) -> Option<usize>;
    /// The request's next bytes into `out`: how many.
    fn request(&self, turn: u32, out: &mut [u8]) -> usize;
    /// Room for plain bytes out.
    fn out_room(&self) -> usize;
    /// Plain bytes out (as many as [`Self::out_room`] said).
    fn out(&self, turn: u32, d: &[u8]);
    /// Bytes from the wire into `to`: how many.
    fn wire_in(&self, turn: u32, to: &mut [u8]) -> usize;
    /// The connection over, for `f`.
    fn fail(&self, turn: u32, f: Fault);
}

impl<S: Share> Desk for S {
    fn asked(&self, host: &mut [u8; HOST]) -> Option<(u32, usize, [u8; 32])> {
        self.with(|r| {
            *host = r.host;
            let seed = core::mem::take(&mut r.seed);
            r.asked().then_some((r.turn, r.host_n, seed))
        })
    }
    fn wire_out(&self, turn: u32, up: bool, d: &[u8]) -> Option<usize> {
        self.with(|r| {
            (r.turn == turn).then(|| {
                r.up = up;
                r.to.put(d)
            })
        })
    }
    fn request(&self, turn: u32, out: &mut [u8]) -> usize {
        self.with(|r| if r.turn == turn { r.ask.take(out) } else { 0 })
    }
    fn out_room(&self) -> usize {
        self.with(|r| r.out.room())
    }
    fn out(&self, turn: u32, d: &[u8]) {
        self.with(|r| {
            if r.turn == turn {
                r.out.put(d);
            }
        });
    }
    fn wire_in(&self, turn: u32, to: &mut [u8]) -> usize {
        self.with(|r| if r.turn == turn { r.from.take(to) } else { 0 })
    }
    fn fail(&self, turn: u32, f: Fault) {
        self.with(|r| {
            if r.turn == turn {
                r.over = Some(f);
            }
        });
    }
}

/// The caller's side.
pub struct End<S: Share> {
    share: S,
    /// Taken from the relay, not sent yet: `[out_at..out_n)`.
    out: [u8; 1_024],
    out_at: usize,
    out_n: usize,
    room: [u8; 1_460],
}

impl<S: Share> End<S> {
    /// Over `share`.
    pub const fn new(share: S) -> Self {
        Self {
            share,
            out: [0; 1_024],
            out_at: 0,
            out_n: 0,
            room: [0; 1_460],
        }
    }

    /// A connection to `host` asked for, in place of any before, its keys
    /// drawn from `seed` (fresh for each): `false` if it is no host.
    pub fn start(&mut self, host: &str, seed: [u8; 32]) -> bool {
        self.stop();
        let h = host.as_bytes();
        if h.is_empty() || h.len() > HOST {
            return false;
        }
        self.share.with(|r| {
            r.host[..h.len()].copy_from_slice(h);
            (r.host_n, r.seed, r.wanted) = (h.len(), seed, true);
        });
        self.share.wake();
        true
    }

    /// The connection dropped.
    pub fn stop(&mut self) {
        (self.out_at, self.out_n) = (0, 0);
        self.share.with(Relay::clear);
        self.share.wake();
    }

    /// The bytes to send next.
    pub fn to_send(&mut self) -> &[u8] {
        if self.out_at == self.out_n {
            let out = &mut self.out;
            self.out_n = self.share.with(|r| r.to.take(out));
            self.out_at = 0;
            if self.out_n > 0 {
                self.share.wake();
            }
        }
        &self.out[self.out_at..self.out_n]
    }

    /// `n` of them sent.
    pub fn sent(&mut self, n: usize) {
        self.out_at = (self.out_at + n).min(self.out_n);
    }

    /// Room for bytes received (none while the worker is behind).
    pub fn room(&mut self) -> &mut [u8] {
        let n = self.share.with(|r| r.from.room()).min(self.room.len());
        &mut self.room[..n]
    }

    /// `n` bytes put there.
    ///
    /// # Errors
    /// [`Fault`]: the connection is over.
    pub fn received(&mut self, n: usize) -> Result<(), Fault> {
        let d = &self.room[..n.min(self.room.len())];
        let over = self.share.with(|r| {
            r.from.put(d);
            r.over
        });
        self.share.wake();
        over.map_or(Ok(()), Err)
    }

    /// `data` sent through it: `false` until the server has proved itself
    /// (or while there's no room).
    ///
    /// # Errors
    /// [`Fault`]: the connection is over.
    pub fn write(&mut self, data: &[u8]) -> Result<bool, Fault> {
        let r = self.share.with(|r| match r.over {
            Some(f) => Err(f),
            None if r.up && r.ask.room() >= data.len() => {
                r.ask.put(data);
                Ok(true)
            }
            None => Ok(false),
        })?;
        if r {
            self.share.wake();
        }
        Ok(r)
    }

    /// Plain bytes into `out`: how many (0: none yet).
    ///
    /// # Errors
    /// [`Fault`]: the connection is over, all it gave read.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, Fault> {
        let mut n = 0;
        let over = self.share.with(|r| {
            let k = out.len().min(1_460);
            n = r.out.take(&mut out[..k]);
            r.over
        });
        if n > 0 {
            self.share.wake();
        }
        match over {
            Some(f) if n == 0 => Err(f),
            _ => Ok(n),
        }
    }
}
