//! The headset profiles' control channel, this side as the audio gateway
//! (HFP 1.7 and HSP): AT commands read from RFCOMM, answered, and what
//! matters to the OS reported: the service level connection, the
//! headset's battery, its volume and its button. No allocation and no
//! I/O: bytes come in as RFCOMM delivers them, answers go out through the
//! caller's `send`.
//!
//! Rule 0. Windows Mobile's audio gateway on a device with no phone
//! answers the call indicators and little else, so a headset's battery
//! is never seen. Ours claims no phone features it hasn't got (no calls,
//! no three-way, no voice dialing: each answered ERROR), offers HFP 1.7's
//! HF indicators so the headset reports its battery, also reads the
//! battery extension most headsets speak (`AT+IPHONEACCEV`, as Android
//! does), and keeps each command line to 64 bytes: a longer one is thrown
//! away whole and answered ERROR, never read past.

/// The longest command line kept.
pub const LINE: usize = 64;

/// This gateway's features (+BRSF): HF indicators (bit 10) only.
pub const AG_FEATURES: u16 = HF_INDICATORS;
/// The HF indicators feature bit (in both sides' +BRSF).
const HF_INDICATORS: u16 = 1 << 10;
/// The HF indicator for the battery (Bluetooth's assigned number 2).
const IND_BATTERY: u32 = 2;

/// What a line meant to the OS.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// Nothing new.
    Nothing,
    /// The service level connection is up: the headset is connected.
    Connected,
    /// The headset's battery, percent.
    Battery(u8),
    /// The headset set its speaker volume (0-15).
    Speaker(u8),
    /// The headset set its microphone gain (0-15).
    Mic(u8),
    /// The headset's button (HSP's `AT+CKPD=200`).
    Button,
}

/// One headset's control channel.
#[derive(Clone, Debug)]
pub struct Ag {
    line: [u8; LINE],
    len: usize,
    /// A line too long is being thrown away until its end.
    spilling: bool,
    /// The headset's features (+BRSF), once said.
    hf: Option<u32>,
    connected: bool,
    /// HF indicators in this gateway's features ([`Ag::without_indicators`]).
    indicators: bool,
}

impl Default for Ag {
    fn default() -> Self {
        Self::new()
    }
}

/// Unsigned decimal, at most 9 digits.
fn num(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 9 || !s.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(s.iter().fold(0, |n, &d| n * 10 + u32::from(d - b'0')))
}

fn digits(mut v: u32, out: &mut [u8; 10]) -> &[u8] {
    let mut i = out.len();
    loop {
        i -= 1;
        out[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            return &out[i..];
        }
    }
}

impl Ag {
    /// A channel just opened.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            line: [0; LINE],
            len: 0,
            spilling: false,
            hf: None,
            connected: false,
            indicators: true,
        }
    }

    /// HF indicators left out of this gateway's features (a headset known
    /// to fail with them: Android's interop list): no `+BIND`, and the
    /// service level connection is up at `+CMER`.
    pub fn without_indicators(&mut self) {
        self.indicators = false;
    }

    fn features(&self) -> u16 {
        if self.indicators {
            AG_FEATURES
        } else {
            AG_FEATURES & !HF_INDICATORS
        }
    }

    /// Whether the service level connection is up.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.connected
    }

    /// The headset's features, once it said them.
    #[must_use]
    pub fn hf_features(&self) -> Option<u32> {
        self.hf
    }

    /// Bytes from the channel (any split): each finished line answered,
    /// the notes given to `note` in order.
    pub fn input(&mut self, bytes: &[u8], send: &mut dyn FnMut(&[u8]), note: &mut dyn FnMut(Note)) {
        for &b in bytes {
            if b == b'\r' {
                if self.spilling {
                    self.spilling = false;
                    reply(send, &[b"ERROR"]);
                } else if self.len > 0 {
                    let mut l = [0u8; LINE];
                    let n = self.len;
                    l[..n].copy_from_slice(&self.line[..n]);
                    self.len = 0;
                    let got = self.command(&l[..n], send);
                    if got != Note::Nothing {
                        note(got);
                    }
                }
            } else if b == b'\n' || (self.len == 0 && b == b' ') {
                // Line feeds and leading spaces between commands.
            } else if self.spilling {
            } else if self.len == LINE {
                self.spilling = true;
                self.len = 0;
            } else {
                self.line[self.len] = b.to_ascii_uppercase();
                self.len += 1;
            }
        }
    }

    fn command(&mut self, l: &[u8], send: &mut dyn FnMut(&[u8])) -> Note {
        let Some(c) = l.strip_prefix(b"AT") else {
            reply(send, &[b"ERROR"]);
            return Note::Nothing;
        };
        let mut d = [0u8; 10];
        if let Some(v) = c.strip_prefix(b"+BRSF=") {
            let Some(f) = num(v) else {
                return error(send);
            };
            self.hf = Some(f);
            reply(
                send,
                &[b"+BRSF: ", digits(u32::from(self.features()), &mut d)],
            );
            return ok(send);
        }
        if !self.indicators && (c.starts_with(b"+BIND") || c.starts_with(b"+BIEV")) {
            return error(send);
        }
        match c {
            b"+CIND=?" => {
                reply(
                    send,
                    &[b"+CIND: (\"service\",(0,1)),(\"call\",(0,1)),(\"callsetup\",(0-3)),(\"callheld\",(0-2)),(\"signal\",(0-5)),(\"roam\",(0,1)),(\"battchg\",(0-5))"],
                );
                return ok(send);
            }
            // No network, no call: the X51v has no phone.
            b"+CIND?" => {
                reply(send, &[b"+CIND: 0,0,0,0,0,0,5"]);
                return ok(send);
            }
            b"+BIND=?" => {
                reply(send, &[b"+BIND: (2)"]);
                return ok(send);
            }
            b"+BIND?" => {
                reply(send, &[b"+BIND: 2,1"]);
                ok(send);
                return self.up();
            }
            b"+CLCC" | b"+BTRH?" | b"+CLIP=1" | b"+CCWA=1" | b"+CMEE=1" | b"+NREC=0" => {
                return ok(send);
            }
            b"+CKPD=200" => {
                ok(send);
                return Note::Button;
            }
            _ => {}
        }
        if let Some(v) = c.strip_prefix(b"+CMER=") {
            // 3,0,0,1: indicator events on. With HF indicators the line
            // is up after +BIND; without, here (HFP 1.7, 4.2.1).
            ok(send);
            // indicators in use only when both sides have them
            let hf_ind = self.indicators && self.hf.is_some_and(|f| f & 1 << 8 != 0);
            return if v.ends_with(b",1") && !hf_ind {
                self.up()
            } else {
                Note::Nothing
            };
        }
        if c.starts_with(b"+BIND=") || c.starts_with(b"+BIA=") || c.starts_with(b"+COPS=") {
            return ok(send);
        }
        if c == b"+COPS?" {
            reply(send, &[b"+COPS: 0"]);
            return ok(send);
        }
        if let Some(v) = c.strip_prefix(b"+VGS=") {
            return match num(v).filter(|&g| g <= 15) {
                Some(g) => {
                    ok(send);
                    Note::Speaker(g as u8)
                }
                None => error(send),
            };
        }
        if let Some(v) = c.strip_prefix(b"+VGM=") {
            return match num(v).filter(|&g| g <= 15) {
                Some(g) => {
                    ok(send);
                    Note::Mic(g as u8)
                }
                None => error(send),
            };
        }
        if let Some(v) = c.strip_prefix(b"+BIEV=") {
            let mut it = v.split(|&b| b == b',');
            let (Some(i), Some(x), None) =
                (it.next().and_then(num), it.next().and_then(num), it.next())
            else {
                return error(send);
            };
            if i != IND_BATTERY || x > 100 {
                return error(send);
            }
            ok(send);
            return Note::Battery(x as u8);
        }
        if let Some(v) = c.strip_prefix(b"+XAPL=") {
            // The headset's vendor, product and version, then the features
            // it offers; bit 1 is its battery reports.
            let f = v.rsplit(|&b| b == b',').next().and_then(num).unwrap_or(0);
            reply(send, &[b"+XAPL=iPhone,", digits(f & 2, &mut d)]);
            return ok(send);
        }
        if let Some(v) = c.strip_prefix(b"+IPHONEACCEV=") {
            // A count, then key and value pairs; key 1 is the battery,
            // 0-9 in tenths.
            let mut it = v.split(|&b| b == b',').map(num);
            let Some(Some(n)) = it.next() else {
                return error(send);
            };
            let mut battery = None;
            for _ in 0..n.min(8) {
                match (it.next().flatten(), it.next().flatten()) {
                    (Some(1), Some(x)) if x <= 9 => battery = Some((x as u8 + 1) * 10),
                    (Some(_), Some(_)) => {}
                    _ => return error(send),
                }
            }
            ok(send);
            return battery.map_or(Note::Nothing, Note::Battery);
        }
        // Calls, three-way, voice dialing, codecs and the rest: not here.
        error(send)
    }

    fn up(&mut self) -> Note {
        if self.connected {
            Note::Nothing
        } else {
            self.connected = true;
            Note::Connected
        }
    }
}

/// `\r\n` then the parts then `\r\n`, in one send.
fn reply(send: &mut dyn FnMut(&[u8]), parts: &[&[u8]]) {
    let mut b = [0u8; 256];
    b[..2].copy_from_slice(b"\r\n");
    let mut n = 2;
    for p in parts {
        b[n..n + p.len()].copy_from_slice(p);
        n += p.len();
    }
    b[n..n + 2].copy_from_slice(b"\r\n");
    send(&b[..n + 2]);
}

fn ok(send: &mut dyn FnMut(&[u8])) -> Note {
    reply(send, &[b"OK"]);
    Note::Nothing
}

fn error(send: &mut dyn FnMut(&[u8])) -> Note {
    reply(send, &[b"ERROR"]);
    Note::Nothing
}
