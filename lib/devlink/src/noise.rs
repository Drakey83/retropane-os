//! The Noise Protocol Framework (revision 34), the two patterns the link
//! uses, over X25519, ChaCha20-Poly1305 and SHA-256:
//!
//! - **XX**, the first time: neither side knows the other; each sends its
//!   lasting key, sealed, and learns the other's.
//! - **KK**, ever after: both know both keys, so a stranger can't finish
//!   it, and nothing is shown or asked.
//!
//! Every point is checked not to be one of small order (an all-zero shared
//! secret), and a handshake or a session that meets one bad message is
//! dead: no second try under the same keys. The first message of either
//! pattern can be played again by anyone who recorded it, so nothing is
//! ever carried in one: [`Handshake::read`] hands back what came, and the
//! link sends none.

use rp_crypto::{Sha256, aead, hkdf, x25519};

use crate::Bad;
use crate::frame::{DATA_MAX, Frame, HEAD, Kind, TAG, head};

/// A key, private or public.
pub type Key = [u8; 32];

const XX: &[u8; 32] = b"Noise_XX_25519_ChaChaPoly_SHA256";
const KK: &[u8; 32] = b"Noise_KK_25519_ChaChaPoly_SHA256";

/// Which end of the handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Speaks first (the PC).
    Initiator,
    /// Answers (the X51v).
    Responder,
}

/// What a message does, in order.
#[derive(Clone, Copy)]
enum Token {
    E,
    S,
    Ee,
    Es,
    Se,
    Ss,
}

const XX_MESSAGES: &[&[Token]] = &[
    &[Token::E],
    &[Token::E, Token::Ee, Token::S, Token::Es],
    &[Token::S, Token::Se],
];
const KK_MESSAGES: &[&[Token]] = &[
    &[Token::E, Token::Es, Token::Ss],
    &[Token::E, Token::Ee, Token::Se],
];

/// One direction's key and count.
struct Cipher {
    key: Key,
    n: u64,
}

impl Cipher {
    fn nonce(&mut self) -> Result<[u8; aead::NONCE], Bad> {
        // (the last one is never used: Noise 5.1)
        if self.n == u64::MAX {
            return Err(Bad);
        }
        let mut b = [0; aead::NONCE];
        b[4..].copy_from_slice(&self.n.to_le_bytes());
        self.n += 1;
        Ok(b)
    }

    fn seal(&mut self, aad: &[u8], data: &mut [u8]) -> Result<[u8; TAG], Bad> {
        let n = self.nonce()?;
        Ok(aead::seal(&self.key, &n, aad, data))
    }

    /// `sealed` (its tag last) opened where it lies: its data.
    fn open<'a>(&mut self, aad: &[u8], sealed: &'a mut [u8]) -> Result<&'a mut [u8], Bad> {
        let at = sealed.len().checked_sub(TAG).ok_or(Bad)?;
        let (data, tag) = sealed.split_at_mut(at);
        let tag: &[u8; TAG] = (&*tag).try_into().map_err(|_| Bad)?;
        let n = self.nonce()?;
        if aead::open(&self.key, &n, aad, data, tag) {
            Ok(data)
        } else {
            Err(Bad)
        }
    }
}

impl Drop for Cipher {
    fn drop(&mut self) {
        self.key.fill(0);
        core::hint::black_box(&self.key);
    }
}

/// The handshake's running hash and key (Noise 5.2).
struct Symmetric {
    ck: Key,
    h: Key,
    cipher: Option<Cipher>,
}

/// Noise's HKDF with two outputs.
fn derive(ck: &Key, ikm: &[u8]) -> (Key, Key) {
    let mut o = [0u8; 64];
    // (64 bytes are far inside HKDF's limit: never `false`)
    let _ = hkdf::expand(&hkdf::extract(ck, ikm), &[], &mut o);
    let (mut a, mut b) = ([0; 32], [0; 32]);
    a.copy_from_slice(&o[..32]);
    b.copy_from_slice(&o[32..]);
    o.fill(0);
    core::hint::black_box(&o);
    (a, b)
}

impl Symmetric {
    fn mix_hash(&mut self, data: &[u8]) {
        let mut s = Sha256::new();
        s.update(&self.h);
        s.update(data);
        self.h = s.finish();
    }

    fn mix_key(&mut self, ikm: &Key) {
        let (ck, key) = derive(&self.ck, ikm);
        self.ck = ck;
        self.cipher = Some(Cipher { key, n: 0 });
    }

    /// `out[..n]` sealed (once there is a key) with its tag after it: the
    /// length written.
    fn seal(&mut self, out: &mut [u8], n: usize) -> Result<usize, Bad> {
        let h = self.h;
        let len = if let Some(c) = &mut self.cipher {
            let (data, tag) = out.get_mut(..n + TAG).ok_or(Bad)?.split_at_mut(n);
            tag.copy_from_slice(&c.seal(&h, data)?);
            n + TAG
        } else {
            n
        };
        self.mix_hash(out.get(..len).ok_or(Bad)?);
        Ok(len)
    }

    fn open<'a>(&mut self, b: &'a mut [u8]) -> Result<&'a mut [u8], Bad> {
        let h = self.h;
        // (the hash takes the sealed bytes, so before they are opened)
        self.mix_hash(b);
        match &mut self.cipher {
            Some(c) => c.open(&h, b),
            None => Ok(b),
        }
    }
}

impl Drop for Symmetric {
    fn drop(&mut self) {
        self.ck.fill(0);
        core::hint::black_box(&self.ck);
    }
}

/// A handshake under way.
pub struct Handshake {
    sym: Symmetric,
    role: Role,
    messages: &'static [&'static [Token]],
    step: usize,
    s: Key,
    e: Key,
    rs: Option<Key>,
    re: Option<Key>,
    dead: bool,
}

impl Handshake {
    /// The first meeting: our lasting private key `s` and a fresh random
    /// one `e`, never used before.
    #[must_use]
    pub fn xx(role: Role, prologue: &[u8], s: Key, e: Key) -> Self {
        Self::new(XX, XX_MESSAGES, role, prologue, (s, e), None)
    }

    /// A partner met before, by its lasting public key `peer`.
    #[must_use]
    pub fn kk(role: Role, prologue: &[u8], s: Key, peer: Key, e: Key) -> Self {
        let mut hs = Self::new(KK, KK_MESSAGES, role, prologue, (s, e), Some(peer));
        let ours = x25519::public(&hs.s);
        let (i, r) = match role {
            Role::Initiator => (ours, peer),
            Role::Responder => (peer, ours),
        };
        hs.sym.mix_hash(&i);
        hs.sym.mix_hash(&r);
        hs
    }

    fn new(
        name: &[u8; 32],
        messages: &'static [&'static [Token]],
        role: Role,
        prologue: &[u8],
        (s, e): (Key, Key),
        rs: Option<Key>,
    ) -> Self {
        let mut sym = Symmetric {
            ck: *name,
            h: *name,
            cipher: None,
        };
        sym.mix_hash(prologue);
        Self {
            sym,
            role,
            messages,
            step: 0,
            s,
            e,
            rs,
            re: None,
            dead: false,
        }
    }

    /// Whether the next message is ours to write.
    #[must_use]
    pub fn ours(&self) -> bool {
        !self.done() && (self.step.is_multiple_of(2)) == (self.role == Role::Initiator)
    }

    /// Whether every message has passed.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.step == self.messages.len()
    }

    fn dh(&mut self, t: Token) -> Result<(), Bad> {
        let first = self.role == Role::Initiator;
        let (ours, theirs) = match (t, first) {
            (Token::Ee, _) => (&self.e, self.re),
            (Token::Es, true) | (Token::Se, false) => (&self.e, self.rs),
            (Token::Es, false) | (Token::Se, true) => (&self.s, self.re),
            (Token::Ss, _) => (&self.s, self.rs),
            (Token::E | Token::S, _) => return Err(Bad),
        };
        let mut z = x25519::shared(ours, &theirs.ok_or(Bad)?).ok_or(Bad)?;
        self.sym.mix_key(&z);
        z.fill(0);
        core::hint::black_box(&z);
        Ok(())
    }

    /// The next message, carrying `payload`, into `out`: its length.
    ///
    /// # Errors
    /// Not our turn, no room, or the handshake is dead.
    pub fn write(&mut self, payload: &[u8], out: &mut [u8]) -> Result<usize, Bad> {
        if self.dead || !self.ours() {
            return Err(Bad);
        }
        let r = self.write_tokens(payload, out);
        self.dead |= r.is_err();
        r
    }

    fn write_tokens(&mut self, payload: &[u8], out: &mut [u8]) -> Result<usize, Bad> {
        let mut at = 0;
        for &t in self.messages[self.step] {
            match t {
                Token::E => {
                    let p = x25519::public(&self.e);
                    out.get_mut(at..at + 32).ok_or(Bad)?.copy_from_slice(&p);
                    self.sym.mix_hash(&p);
                    at += 32;
                }
                Token::S => {
                    let o = out.get_mut(at..).ok_or(Bad)?;
                    o.get_mut(..32)
                        .ok_or(Bad)?
                        .copy_from_slice(&x25519::public(&self.s));
                    at += self.sym.seal(o, 32)?;
                }
                t => self.dh(t)?,
            }
        }
        let o = out.get_mut(at..).ok_or(Bad)?;
        o.get_mut(..payload.len())
            .ok_or(Bad)?
            .copy_from_slice(payload);
        at += self.sym.seal(o, payload.len())?;
        self.step += 1;
        Ok(at)
    }

    /// The peer's next message, opened where it lies: what it carried.
    ///
    /// # Errors
    /// Not the peer's turn, or not genuine: the handshake is dead.
    pub fn read<'a>(&mut self, msg: &'a mut [u8]) -> Result<&'a mut [u8], Bad> {
        if self.dead || self.done() || self.ours() {
            return Err(Bad);
        }
        let r = self.read_tokens(msg);
        self.dead |= r.is_err();
        r
    }

    fn read_tokens<'a>(&mut self, mut msg: &'a mut [u8]) -> Result<&'a mut [u8], Bad> {
        for &t in self.messages[self.step] {
            match t {
                Token::E => {
                    let (p, rest) = msg.split_at_mut_checked(32).ok_or(Bad)?;
                    let p: Key = (&*p).try_into().map_err(|_| Bad)?;
                    self.sym.mix_hash(&p);
                    self.re = Some(p);
                    msg = rest;
                }
                Token::S => {
                    let n = 32 + if self.sym.cipher.is_some() { TAG } else { 0 };
                    let (p, rest) = msg.split_at_mut_checked(n).ok_or(Bad)?;
                    let p = self.sym.open(p)?;
                    self.rs = Some((&*p).try_into().map_err(|_| Bad)?);
                    msg = rest;
                }
                t => self.dh(t)?,
            }
        }
        let data = self.sym.open(msg)?;
        self.step += 1;
        Ok(data)
    }

    /// The session, once every message has passed.
    ///
    /// # Errors
    /// It isn't done, or it is dead.
    pub fn finish(self) -> Result<Session, Bad> {
        if self.dead || !self.done() {
            return Err(Bad);
        }
        let (a, b) = derive(&self.sym.ck, &[]);
        let (send, receive) = match self.role {
            Role::Initiator => (a, b),
            Role::Responder => (b, a),
        };
        Ok(Session {
            send: Cipher { key: send, n: 0 },
            receive: Cipher { key: receive, n: 0 },
            hash: self.sym.h,
            role: self.role,
            peer: self.rs.ok_or(Bad)?,
            dead: false,
        })
    }
}

impl Drop for Handshake {
    fn drop(&mut self) {
        self.s.fill(0);
        self.e.fill(0);
        core::hint::black_box((&self.s, &self.e));
    }
}

/// An open session: messages both ways, each sealed under its place in the
/// order, so one dropped, repeated, moved or changed ends it.
pub struct Session {
    send: Cipher,
    receive: Cipher,
    hash: Key,
    role: Role,
    peer: Key,
    dead: bool,
}

impl Session {
    /// Which end this is.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// The handshake's hash: the same at both ends, another every session.
    #[must_use]
    pub const fn hash(&self) -> &Key {
        &self.hash
    }

    /// The peer's lasting public key, proven.
    #[must_use]
    pub const fn peer(&self) -> &Key {
        &self.peer
    }

    /// The `n` bytes at `out[HEAD..]` made a whole frame in place, `flags`
    /// in its header: the frame's length.
    ///
    /// # Errors
    /// Too long, no room for the tag, flags there are none of, or the
    /// session is over.
    pub fn seal(&mut self, flags: u8, out: &mut [u8], n: usize) -> Result<usize, Bad> {
        if self.dead || n > DATA_MAX {
            return Err(Bad);
        }
        let h = head(Kind::Message, flags, n + TAG).ok_or(Bad)?;
        let f = out.get_mut(..HEAD + n + TAG).ok_or(Bad)?;
        f[..HEAD].copy_from_slice(&h);
        let (data, tag) = f[HEAD..].split_at_mut(n);
        tag.copy_from_slice(&self.send.seal(&h, data)?);
        Ok(f.len())
    }

    /// A sealed message opened where it lies: its flags and data.
    ///
    /// # Errors
    /// Not the next one, or not as it was sent: the session is over.
    pub fn open<'a>(&mut self, f: Frame<'a>) -> Result<(u8, &'a mut [u8]), Bad> {
        if self.dead || f.kind != Kind::Message {
            self.dead = true;
            return Err(Bad);
        }
        let r = self.receive.open(&f.head, f.payload);
        self.dead |= r.is_err();
        r.map(|d| (f.head[5], d))
    }

    /// The receiving end of a session whose sender's key is `key`, with no
    /// handshake (a hostile-bytes test opens thousands).
    #[cfg(test)]
    pub(crate) const fn receiving(key: Key) -> Self {
        Self {
            send: Cipher { key, n: 0 },
            receive: Cipher { key, n: 0 },
            hash: [0; 32],
            role: Role::Responder,
            peer: [0; 32],
            dead: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn raw(&mut self, sending: bool, data: &mut [u8]) -> Result<[u8; TAG], Bad> {
        if sending {
            self.send.seal(&[], data)
        } else {
            self.receive.seal(&[], data)
        }
    }
}
