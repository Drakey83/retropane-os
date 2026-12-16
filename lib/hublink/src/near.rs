//! LegacySync on the same network as the X51v: found, proven and spoken to
//! without Tailscale (the owner, 2026-12-16: "have local play, not needing
//! the tailscale, if your computer and the pda are on the same local
//! network"). The same code at both ends.
//!
//! Rule 0. A cast app finds its receiver by multicast DNS, which tells
//! everyone on the network what it is, and then speaks TLS to a certificate
//! nobody checks; a media server on the home network mostly speaks in the
//! clear. Ours calls out once and is answered only by a PC that holds the
//! key the dock handed over, says nothing of itself to anyone else, needs no
//! address kept (a router may give the PC another any day), and seals both
//! ways under keys both ends work out from that key and two fresh numbers:
//! two HMACs each where TLS spends a second of the X51v's time on curve
//! sums. The key itself never crosses the network, and what is recorded or
//! relayed opens nothing.

use rp_crypto::{HmacSha256, aead, ct_eq};

/// Where LegacySync listens, for the call (UDP) and unless told otherwise
/// for the connection (TCP).
pub const PORT: u16 = 8443;
/// The call's length: longer than its answer, so a PC is no amplifier.
pub const CALL: usize = 48;
/// The answer's.
pub const ANSWER: usize = 40;
/// A fresh number's.
pub const NONCE: usize = 16;
/// The connection's first bytes from the X51v.
pub const HELLO: usize = 6 + NONCE;
/// The most a frame carries.
pub const FRAME: usize = 1024;
/// A frame's length before it and its tag after.
pub const OVER: usize = 2 + 16;

const CALLED: &[u8; 6] = b"RPLS1?";
const HERE: &[u8; 6] = b"RPLS1!";
/// How the connection's first bytes begin (no HTTP method's).
pub const HI: &[u8; 6] = b"RPLS1>";

fn mac(key: &[u8], what: &[u8], a: &[u8], b: &[u8]) -> [u8; 32] {
    let mut h = HmacSha256::new(key);
    for p in [what, a, b] {
        h.update(p);
    }
    h.finish()
}

/// The X51v's call to the whole network.
#[must_use]
pub fn call(nonce: &[u8; NONCE]) -> [u8; CALL] {
    let mut m = [0; CALL];
    m[..6].copy_from_slice(CALLED);
    m[6..HELLO].copy_from_slice(nonce);
    m
}

/// The PC's answer to `msg` (`port`: where its connections go); `None`: not
/// a call.
#[must_use]
pub fn answer(key: &[u8], msg: &[u8], port: u16) -> Option<[u8; ANSWER]> {
    if msg.len() != CALL || !msg.starts_with(CALLED) {
        return None;
    }
    let mut m = [0; ANSWER];
    m[..6].copy_from_slice(HERE);
    m[6..8].copy_from_slice(&port.to_le_bytes());
    m[8..].copy_from_slice(&mac(key, b"here", &msg[6..HELLO], &port.to_le_bytes()));
    Some(m)
}

/// The port `msg` names, if it answers the call of `nonce` and comes from
/// the PC that holds `key`.
#[must_use]
pub fn answered(key: &[u8], nonce: &[u8; NONCE], msg: &[u8]) -> Option<u16> {
    if msg.len() != ANSWER || !msg.starts_with(HERE) {
        return None;
    }
    let ok = ct_eq(&msg[8..], &mac(key, b"here", nonce, &msg[6..8]));
    ok.then(|| u16::from_le_bytes([msg[6], msg[7]]))
}

/// The connection's first bytes: the X51v's fresh number. The PC's
/// ([`NONCE`] bytes) comes back, and then frames both ways.
#[must_use]
pub fn hello(nonce: &[u8; NONCE]) -> [u8; HELLO] {
    let mut m = [0; HELLO];
    m[..6].copy_from_slice(HI);
    m[6..].copy_from_slice(nonce);
    m
}

/// One direction's frames: its key, and how many have gone.
pub struct Way {
    key: [u8; 32],
    n: u64,
}

/// The two directions' (up from the X51v, down to it), from the key and both
/// fresh numbers: a recorded connection played again meets another of the
/// PC's, and opens nothing.
#[must_use]
pub fn ways(key: &[u8], x51v: &[u8; NONCE], pc: &[u8; NONCE]) -> (Way, Way) {
    let way = |what: &[u8]| Way {
        key: mac(key, what, x51v, pc),
        n: 0,
    };
    (way(b"up"), way(b"down"))
}

impl Way {
    fn nonce(&mut self) -> [u8; aead::NONCE] {
        let mut b = [0; aead::NONCE];
        b[..8].copy_from_slice(&self.n.to_le_bytes());
        // (never twice under one key: 2^64 frames)
        self.n += 1;
        b
    }

    /// The `n` bytes at `f[2..]` sealed where they lie: the frame's whole
    /// length, or 0 if it can't be one.
    pub fn seal(&mut self, f: &mut [u8], n: usize) -> usize {
        if n == 0 || n > FRAME || f.len() < n + OVER {
            return 0;
        }
        let len = (n as u16).to_le_bytes();
        f[..2].copy_from_slice(&len);
        let nonce = self.nonce();
        let tag = aead::seal(&self.key, &nonce, &len, &mut f[2..2 + n]);
        f[2 + n..n + OVER].copy_from_slice(&tag);
        n + OVER
    }

    /// The whole frame `f` opened where it lies (its bytes from 2, all but
    /// the last 16): whether it is the next one, as it was sent.
    #[must_use]
    pub fn open(&mut self, f: &mut [u8]) -> bool {
        let Some((head, rest)) = f.split_at_mut_checked(2) else {
            return false;
        };
        let Some(n) = rest.len().checked_sub(16) else {
            return false;
        };
        let (data, tag) = rest.split_at_mut(n);
        let Ok(tag) = <&[u8; 16]>::try_from(&*tag) else {
            return false;
        };
        let nonce = self.nonce();
        length([head[0], head[1]]) == Some(n + 16) && aead::open(&self.key, &nonce, head, data, tag)
    }
}

/// How many bytes follow a frame's first two; `None`: no frame of ours.
#[must_use]
pub fn length(b: [u8; 2]) -> Option<usize> {
    let n = usize::from(u16::from_le_bytes(b));
    (n > 0 && n <= FRAME).then_some(n + 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";

    #[test]
    fn only_the_pc_with_the_key_answers_the_call_asked() {
        let n = [7; NONCE];
        let a = answer(KEY, &call(&n), 8443).unwrap();
        assert_eq!(answered(KEY, &n, &a), Some(8443));
        assert_eq!(answered(b"another", &n, &a), None);
        assert_eq!(answered(KEY, &[8; NONCE], &a), None, "another call's");
        for i in 0..ANSWER {
            let mut b = a;
            b[i] ^= 1;
            assert_eq!(answered(KEY, &n, &b), None, "byte {i}");
        }
        assert_eq!(answered(KEY, &n, &a[..39]), None);
        assert!(answer(KEY, &a, 1).is_none() && answer(KEY, &call(&n)[..47], 1).is_none());
        const { assert!(CALL > ANSWER) };
    }

    #[test]
    fn frames_open_once_in_order_and_untouched() {
        let mut up = ways(KEY, &[1; NONCE], &[2; NONCE]).0;
        let (mut up2, mut down2) = ways(KEY, &[1; NONCE], &[2; NONCE]);
        let mut f = [0u8; FRAME + OVER];
        f[2..7].copy_from_slice(b"hello");
        assert_eq!(up.seal(&mut f, 5), 5 + OVER);
        assert!(f[2..7] != *b"hello" && length([f[0], f[1]]) == Some(21));
        let sent = f;
        assert!(up2.open(&mut f[..5 + OVER]) && f[2..7] == *b"hello");
        // the same again, the other way's, or one with a bit changed: none
        f = sent;
        assert!(!up2.open(&mut f[..5 + OVER]));
        f = sent;
        assert!(!down2.open(&mut f[..5 + OVER]));
        for i in 0..5 + OVER {
            let (_, mut d) = ways(KEY, &[1; NONCE], &[2; NONCE]);
            f[2..7].copy_from_slice(b"again");
            let (_, mut down) = ways(KEY, &[1; NONCE], &[2; NONCE]);
            let n = down.seal(&mut f, 5);
            f[i] ^= 0x10;
            assert!(!d.open(&mut f[..n]), "byte {i}");
        }
        // another connection's numbers, other keys
        let (_, mut d) = ways(KEY, &[1; NONCE], &[3; NONCE]);
        f[2..7].copy_from_slice(b"again");
        let (_, mut down) = ways(KEY, &[1; NONCE], &[2; NONCE]);
        let n = down.seal(&mut f, 5);
        assert!(!d.open(&mut f[..n]));
        // sizes
        assert_eq!((down.seal(&mut f, 0), down.seal(&mut f, FRAME + 1)), (0, 0));
        assert_eq!(down.seal(&mut f[..20], 5), 0);
        assert_eq!((length([0, 0]), length([1, 4])), (None, None));
        for n in 0..OVER {
            assert!(!d.open(&mut [0; OVER][..n]));
        }
        f.fill(9);
        assert_eq!(down.seal(&mut f, FRAME), FRAME + OVER);
    }
}
