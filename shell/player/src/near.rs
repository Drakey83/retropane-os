//! The X51v's end of a connection to LegacySync on the home network
//! ([`rp_hublink::near`]): a [`Tunnel`] as TLS's is, so the station's client
//! carries either. Its frames are opened where they arrive, one at a time
//! (1 KB and 1.6 KB in all), in the pass that reads them: a frame is a few
//! hundred bytes and ChaCha20 takes a kilobyte in well under a millisecond,
//! so it wants no worker of its own.

use rp_hublink::near::{FRAME, HELLO, NONCE, OVER, Way, hello, length, ways};

use crate::stream::{Broken, Tunnel};

/// The longest thing sent in one frame: the request, or a line.
const SEND: usize = 512;

/// The connection, or none.
pub struct Near {
    key: [u8; 32],
    nonce: [u8; NONCE],
    ways: Option<(Way, Way)>,
    out: [u8; SEND + OVER],
    /// What of `out` is still to go.
    to_go: (usize, usize),
    /// The PC's fresh number, then a frame at a time as it comes.
    got: [u8; FRAME + OVER],
    got_n: usize,
    /// What of `got` is opened and not read yet.
    plain: (usize, usize),
}

impl Near {
    /// None yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            key: [0; 32],
            nonce: [0; NONCE],
            ways: None,
            out: [0; SEND + OVER],
            to_go: (0, 0),
            got: [0; FRAME + OVER],
            got_n: 0,
            plain: (0, 0),
        }
    }

    /// The key the next connection is under.
    pub const fn under(&mut self, key: [u8; 32]) {
        self.key = key;
    }

    /// How many bytes `got` waits for: the PC's number, a frame's length,
    /// or a frame.
    fn want(&self) -> usize {
        if self.ways.is_none() {
            NONCE
        } else if self.got_n < 2 {
            2
        } else {
            // (a length that is none was refused as it came)
            2 + length([self.got[0], self.got[1]]).unwrap_or(0)
        }
    }
}

/// The same sealed connection carried inside another tunnel: LegacySync's
/// by its address away from home, over TLS. TLS proves the address's name;
/// the seal proves the two ends to each other, and what is between them
/// (whoever ends the TLS) never has the key or the words.
pub struct Inside<'a> {
    /// Ours.
    pub near: &'a mut Near,
    /// What carries it.
    pub over: &'a mut dyn Tunnel,
    /// Ours' fresh number (never a part of `over`'s seed).
    pub nonce: [u8; NONCE],
}

impl Inside<'_> {
    /// What came through the other one given to ours, until a frame of it
    /// is open and waits to be read.
    fn pull(&mut self) -> Result<(), Broken> {
        loop {
            let room = self.near.room();
            if room.is_empty() {
                return Ok(());
            }
            match self.over.read(room)? {
                0 => return Ok(()),
                n => self.near.received(n)?,
            }
        }
    }
}

impl Tunnel for Inside<'_> {
    fn able(&self) -> bool {
        self.over.able()
    }

    fn start(&mut self, host: &str, seed: [u8; 32]) -> bool {
        let mut own = [0; 32];
        own[..NONCE].copy_from_slice(&self.nonce);
        self.near.start(host, own) && self.over.start(host, seed)
    }

    fn stop(&mut self) {
        self.near.stop();
        self.over.stop();
    }

    fn to_send(&mut self) -> &[u8] {
        let n = self.near.to_send().len();
        // (its end is told by the next read)
        if n > 0 && matches!(self.over.write(self.near.to_send()), Ok(true)) {
            self.near.sent(n);
        }
        self.over.to_send()
    }

    fn sent(&mut self, n: usize) {
        self.over.sent(n);
    }

    fn room(&mut self) -> &mut [u8] {
        self.over.room()
    }

    fn received(&mut self, n: usize) -> Result<(), Broken> {
        self.over.received(n)
    }

    fn write(&mut self, data: &[u8]) -> Result<bool, Broken> {
        self.pull()?;
        self.near.write(data)
    }

    fn read(&mut self, out: &mut [u8]) -> Result<usize, Broken> {
        self.pull()?;
        self.near.read(out)
    }
}

impl Default for Near {
    fn default() -> Self {
        Self::new()
    }
}

impl Tunnel for Near {
    fn able(&self) -> bool {
        true
    }

    fn start(&mut self, _: &str, seed: [u8; 32]) -> bool {
        self.stop();
        self.nonce.copy_from_slice(&seed[..NONCE]);
        self.out[..HELLO].copy_from_slice(&hello(&self.nonce));
        self.to_go = (0, HELLO);
        true
    }

    fn stop(&mut self) {
        (self.ways, self.got_n) = (None, 0);
        (self.to_go, self.plain) = ((0, 0), (0, 0));
    }

    fn to_send(&mut self) -> &[u8] {
        &self.out[self.to_go.0..self.to_go.1]
    }

    fn sent(&mut self, n: usize) {
        self.to_go.0 = (self.to_go.0 + n).min(self.to_go.1);
    }

    fn room(&mut self) -> &mut [u8] {
        if self.plain.0 < self.plain.1 {
            return &mut [];
        }
        let want = self.want();
        &mut self.got[self.got_n..want]
    }

    fn received(&mut self, n: usize) -> Result<(), Broken> {
        self.got_n += n;
        let Some((_, down)) = self.ways.as_mut() else {
            if self.got_n >= NONCE {
                let mut pc = [0; NONCE];
                pc.copy_from_slice(&self.got[..NONCE]);
                self.ways = Some(ways(&self.key, &self.nonce, &pc));
                self.got_n = 0;
            }
            return Ok(());
        };
        if self.got_n < 2 {
            return Ok(());
        }
        let all = 2 + length([self.got[0], self.got[1]]).ok_or(Broken::Lost)?;
        if self.got_n == all {
            if !down.open(&mut self.got[..all]) {
                return Err(Broken::Lost);
            }
            (self.plain, self.got_n) = ((2, all - 16), 0);
        }
        Ok(())
    }

    fn write(&mut self, data: &[u8]) -> Result<bool, Broken> {
        // (the PC has to have said its number, and the last to be gone)
        let Some((up, _)) = self.ways.as_mut() else {
            return Ok(false);
        };
        if self.to_go.0 < self.to_go.1 {
            return Ok(false);
        }
        let Some(to) = self.out.get_mut(2..2 + data.len()) else {
            return Err(Broken::Lost);
        };
        to.copy_from_slice(data);
        let n = up.seal(&mut self.out, data.len());
        self.to_go = (0, n);
        if n == 0 { Err(Broken::Lost) } else { Ok(true) }
    }

    fn read(&mut self, out: &mut [u8]) -> Result<usize, Broken> {
        let n = (self.plain.1 - self.plain.0).min(out.len());
        out[..n].copy_from_slice(&self.got[self.plain.0..self.plain.0 + n]);
        self.plain.0 += n;
        Ok(n)
    }
}
