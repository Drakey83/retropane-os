//! A connection worked on one thread for another: the caller's side
//! ([`End`]) only moves bytes, so it never waits for a signature or a key;
//! the worker ([`serve`]) does the arithmetic in its own time.
//!
//! What others do: a browser gives TLS a thread and passes whole sockets
//! to it; WinINet did the handshake on the caller's thread, which stood
//! still meanwhile. Ours passes bytes through four short fixed queues, each
//! piece moved under a lock held for a packet's copy at most.

use alloc::sync::Arc;

use rustls::ClientConfig;

use crate::client::{Bufs, Client, Fault};

/// The longest host name kept (a DNS name's own limit is 253).
const HOST: usize = 254;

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

/// The worker's side: the connection asked for now worked until another is
/// asked for or it is dropped; returns at once when none is. `seeded` takes
/// the connection's seed before its first key; `wait` rests until
/// [`Share::wake`].
#[inline(never)]
pub fn serve(
    share: &impl Share,
    config: &Arc<ClientConfig>,
    b: &mut Bufs,
    seeded: impl FnOnce([u8; 32]),
    mut wait: impl FnMut(),
) {
    let mut host = [0u8; HOST];
    let Some((turn, n, seed)) = share.with(|r| {
        host = r.host;
        let seed = core::mem::take(&mut r.seed);
        r.asked().then_some((r.turn, r.host_n, seed))
    }) else {
        return;
    };
    seeded(seed);
    let fail = |f: Fault| {
        share.with(|r| {
            if r.turn == turn {
                r.over = Some(f);
            }
        });
    };
    let name = core::str::from_utf8(&host[..n]).unwrap_or("");
    let mut c = match Client::new(config.clone(), name, b) {
        Ok(c) => c,
        Err(f) => return fail(f),
    };
    // (on the heap: the frame is the worker's deepest, under rustls)
    let mut hold = alloc::vec![0u8; 600 + 1_024];
    let (part, plain) = hold.split_at_mut(600);
    loop {
        let mut moved = 0;
        // to the wire
        let up = c.up();
        let Some(n) = share.with(|r| {
            (r.turn == turn).then(|| {
                r.up = up;
                r.to.put(c.to_send())
            })
        }) else {
            return;
        };
        c.sent(n);
        moved += n;
        // the request, once there's room for it whole
        if up && c.to_send().is_empty() {
            let n = share.with(|r| if r.turn == turn { r.ask.take(part) } else { 0 });
            if n > 0 {
                match c.write(&part[..n]) {
                    Ok(true) => moved += n,
                    Ok(false) => return fail(Fault::Broken),
                    Err(f) => return fail(f),
                }
            }
        }
        // plain bytes out, as much as is wanted
        let room = share.with(|r| r.out.room()).min(plain.len());
        if room > 0 {
            match c.read(&mut plain[..room]) {
                Ok(n) => {
                    share.with(|r| {
                        if r.turn == turn {
                            r.out.put(&plain[..n]);
                        }
                    });
                    moved += n;
                }
                Err(f) => return fail(f),
            }
        }
        // from the wire
        let to = c.room();
        let k = to.len().min(1_460);
        let n = share.with(|r| {
            if r.turn == turn {
                r.from.take(&mut to[..k])
            } else {
                0
            }
        });
        if n > 0 {
            if let Err(f) = c.received(n) {
                return fail(f);
            }
            moved += n;
        }
        if moved == 0 {
            wait();
        }
    }
}
