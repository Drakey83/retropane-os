//! Internet radio's stream (R763, Windows Media Player's Open URL): a URL
//! checked, the request written, the answer's head read, and the station's
//! ICY metadata taken out of the sound in place, its song title kept. Every
//! byte from the network is untrusted (docs/security.md): each parser is
//! bounded, nothing is allocated, and what is kept is printable.
//!
//! Iterate, don't imitate (rule 0). Windows Media Player 10 Mobile streamed
//! through Windows Media's own server protocol and buffered for seconds
//! before a sound; Linux players hand the URL to a library that follows
//! any redirect anywhere and grows its buffers as the server pleases. Ours
//! asks HTTP/1.0 (never chunked), follows at most five redirects (from TLS
//! to plain HTTP only for a radio station's sound), removes the metadata from the sound where it lies (no
//! second buffer, no copy), and gives the player the first byte as it
//! comes: the decoder's own frame search is the only wait.
//!
//! A network's web proxy (Connections, R586's row): Windows Mobile kept one
//! for "My Work Network" with an exceptions list typed by hand; Android
//! keeps one per Wi-Fi network. Ours is per network too; plain `http://`
//! goes to it in absolute form and `https://` through `CONNECT`, the TLS
//! still end to end so the proxy sees the host and port and nothing more;
//! home, Tailscale and link-local addresses never go to it
//! ([`never_proxied`]), so LegacySync near or away needs no exceptions.

/// The longest URL taken. Icecast's own are under 100, but a redirect can
/// carry a signed token (today-0269, the user's: zeno.fm's 302 to
/// surfernetwork was 303 bytes, cut at the old 200, its token broken, the
/// next server bouncing the X51v on and the station failing as NoAnswer).
pub const URL_MAX: usize = 512;
/// A host's name at most (the parser takes 252: DNS's 253 less the dot).
pub const HOST_MAX: usize = 256;
/// Redirects followed at most (R1060: a station's own, then its CDN's
/// token hop, then a node: curl allows 50, browsers 20; five stops a loop
/// within a second or two of the dock's round trips).
const REDIRECTS: u8 = 5;
/// The answer's head read at most (a station's is under 1 KB).
pub const HEAD_MAX: usize = 2048;
/// The song title kept from the metadata.
pub const TITLE_MAX: usize = 64;

/// A proxy's longest host name.
pub const PROXY_MAX: usize = 63;

/// A network's web proxy, set by hand: its host (a name or a dotted IPv4
/// address) and port.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Proxy {
    host: [u8; PROXY_MAX],
    len: u8,
    /// Its port.
    pub port: u16,
}

impl Proxy {
    /// `host` and `port` as a proxy, if they can be one: a host as a URL's
    /// (letters, digits, dots and dashes, neither end a dot or dash), a
    /// port above 0.
    #[must_use]
    pub fn new(host: &[u8], port: u16) -> Option<Self> {
        let ok = !host.is_empty()
            && host.len() <= PROXY_MAX
            && port > 0
            && !host.starts_with(b".")
            && !host.starts_with(b"-")
            && !host.ends_with(b".")
            && !host.ends_with(b"-")
            && host
                .iter()
                .all(|&c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-');
        if !ok {
            return None;
        }
        let mut h = [0u8; PROXY_MAX];
        h[..host.len()].copy_from_slice(host);
        Some(Self {
            host: h,
            len: host.len() as u8,
            port,
        })
    }

    /// Its host.
    #[must_use]
    pub fn host(&self) -> &str {
        core::str::from_utf8(&self.host[..usize::from(self.len)]).unwrap_or("")
    }
}

/// `host` as an IPv4 address, if it is one.
#[must_use]
pub fn ipv4_of(host: &str) -> Option<[u8; 4]> {
    let mut out = [0u8; 4];
    let mut parts = host.split('.');
    for o in &mut out {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 3 {
            return None;
        }
        *o = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Whether `host` is always reached directly, never through a proxy: this
/// X51v itself, the home network's private addresses, Tailscale's
/// (100.64/10, `*.ts.net`) and link-local ones, `.local` names and names of
/// one label (a home network's own). A proxy far away can't reach them, and
/// LegacySync lives there.
#[must_use]
pub fn never_proxied(host: &str) -> bool {
    if let Some([a, b, ..]) = ipv4_of(host) {
        return matches!(
            (a, b),
            (10 | 127, _) | (169, 254) | (192, 168) | (172, 16..=31) | (100, 64..=127)
        );
    }
    let h = host.as_bytes();
    let low = |end: &str| {
        let at = h.len().checked_sub(end.len());
        at.is_some_and(|i| h[i..].eq_ignore_ascii_case(end.as_bytes()))
    };
    !host.contains('.') || low(".local") || low(".ts.net") || low(".localhost")
}

/// The `CONNECT` asked of a proxy for `host`:`port`, into `out`: its
/// length, 0 if `out` is too small.
#[must_use]
pub fn connect_request(host: &str, port: u16, out: &mut [u8]) -> usize {
    let mut p = [0u8; 5];
    let pl = digits(port, &mut p);
    let at = [host.as_bytes(), b":", &p[..pl]];
    let mut n = 0;
    let mut put = |b: &[u8]| {
        let to = out.get_mut(n..n + b.len())?;
        to.copy_from_slice(b);
        n += b.len();
        Some(())
    };
    let ok = (|| {
        put(b"CONNECT ")?;
        at.iter().try_for_each(|b| put(b))?;
        put(b" HTTP/1.0\r\nHost: ")?;
        at.iter().try_for_each(|b| put(b))?;
        put(b"\r\nUser-Agent: RetroPane\r\n\r\n")
    })();
    if ok.is_some() { n } else { 0 }
}

/// `v`'s decimal digits into `out`: how many.
fn digits(v: u16, out: &mut [u8; 5]) -> usize {
    let mut t = [0u8; 5];
    let (mut v, mut k) = (v, 0);
    loop {
        t[k] = b'0' + (v % 10) as u8;
        k += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in 0..k {
        out[i] = t[k - 1 - i];
    }
    k
}

/// A URL that can be streamed: HTTP, plain or over TLS, a host name or
/// IPv4 address, a port, a path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Url<'a> {
    /// `https://`: over TLS.
    pub secure: bool,
    /// The host's name or dotted IPv4 address.
    pub host: &'a str,
    /// The port (80, or 443 over TLS, unless said).
    pub port: u16,
    /// The path and query, `/` at least.
    pub path: &'a str,
}

/// Why a URL can't be streamed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bad {
    /// Neither `http://` nor `https://`, or not a URL.
    NotHttp,
    /// A character a host or path may not hold, or too long.
    Form,
}

/// Whether `c` may sit in a URL's path and query: printable ASCII, no
/// space, quote, angle bracket or backslash (they'd break the request).
fn path_char(c: u8) -> bool {
    c.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&c)
}

impl<'a> Url<'a> {
    /// `s` read as a URL; `http://` may be left off.
    ///
    /// # Errors
    /// [`Bad`] says why it can't be streamed.
    // cold (parsing, setup): built small (H1 made room, ADR-0005)
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn parse(s: &'a str) -> Result<Self, Bad> {
        let s = s.trim();
        if s.is_empty() || s.len() > URL_MAX {
            return Err(Bad::Form);
        }
        // Cut with `get` and searched as bytes: a `str` index or search
        // brings 6 KB of Unicode tables and code for text that is ASCII.
        let b = s.as_bytes();
        let low = |p: &str| {
            b.get(..p.len())
                .is_some_and(|b| b.eq_ignore_ascii_case(p.as_bytes()))
        };
        let secure = low("https://");
        let rest = if low("http://") {
            s.get(7..).ok_or(Bad::Form)?
        } else if secure {
            s.get(8..).ok_or(Bad::Form)?
        } else if b.windows(3).any(|w| w == b"://") {
            return Err(Bad::NotHttp);
        } else {
            s
        };
        let (auth, path) = rest
            .find('/')
            .and_then(|i| rest.split_at_checked(i))
            .unwrap_or((rest, "/"));
        let (host, port) = match auth.rsplit_once(':') {
            Some((host, p)) => {
                let port = p
                    .parse::<u16>()
                    .ok()
                    .filter(|&n| n > 0 && !p.starts_with('+'))
                    .ok_or(Bad::Form)?;
                (host, port)
            }
            None => (auth, if secure { 443 } else { 80 }),
        };
        let host_ok = !host.is_empty()
            && host.len() <= 63 * 4
            && !host.starts_with(['.', '-'])
            && !host.ends_with('-')
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-');
        if !host_ok || !path.bytes().all(path_char) {
            return Err(Bad::Form);
        }
        Ok(Self {
            secure,
            host,
            port,
            path,
        })
    }

    /// The host as an IPv4 address, if it is one.
    #[must_use]
    pub fn ipv4(&self) -> Option<[u8; 4]> {
        ipv4_of(self.host)
    }

    /// The request into `out`: HTTP/1.0 (a body never chunked), the
    /// station asked for its titles. Its length, 0 if `out` is too small.
    #[must_use]
    pub fn request(&self, out: &mut [u8]) -> usize {
        self.request_via(out, false)
    }

    /// The request, to a proxy (`proxied`: the URL whole, as a proxy takes
    /// it) or to the station itself.
    #[must_use]
    pub fn request_via(&self, out: &mut [u8], proxied: bool) -> usize {
        let mut p = [0u8; 6];
        let pl = if proxied && self.port != 80 {
            let mut d = [0u8; 5];
            let k = digits(self.port, &mut d);
            p[0] = b':';
            p[1..=k].copy_from_slice(&d[..k]);
            k + 1
        } else {
            0
        };
        let (scheme, host): (&[u8], &[u8]) = if proxied {
            (b"http://", self.host.as_bytes())
        } else {
            (b"", b"")
        };
        let parts: [&[u8]; 10] = [
            b"GET ",
            scheme,
            host,
            &p[..pl],
            self.path.as_bytes(),
            b" HTTP/1.0\r\nHost: ",
            self.host.as_bytes(),
            b"\r\nUser-Agent: RetroPane\r\nAccept: */*\r\nIcy-MetaData: 1\r\n",
            b"Connection: close\r\n",
            b"\r\n",
        ];
        let mut n = 0;
        for p in parts {
            let Some(to) = out.get_mut(n..n + p.len()) else {
                return 0;
            };
            to.copy_from_slice(p);
            n += p.len();
        }
        n
    }
}

/// The answer's head, as far as the stream needs it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Head {
    /// The status (200; a redirect 301 to 308).
    pub status: u16,
    /// The sound bytes between metadata blocks (0: none).
    pub metaint: u32,
    /// Where `Location:` sits in the head (start, end), for a redirect.
    pub location: Option<(u16, u16)>,
    /// Where the station's `icy-name:` sits (start, end).
    pub name: Option<(u16, u16)>,
    /// The head's length with its blank line: the body starts here.
    pub len: u16,
    /// The body is a playlist or a page, never sound (R1060, the user's:
    /// 7% of the most played answer 200 with an HLS playlist the
    /// directory doesn't mark, and its words went to the decoder as
    /// silence).
    pub listing: bool,
}

impl Head {
    /// The head at the start of `b`: `None` while its blank line hasn't
    /// come, `Some(Err)` if it never can (too long, not HTTP or ICY).
    #[must_use]
    // cold (parsing, setup): built small (H1 made room, ADR-0005)
    #[cfg_attr(target_os = "none", optimize(size))]
    pub fn read(b: &[u8]) -> Option<Result<Self, ()>> {
        let b = &b[..b.len().min(HEAD_MAX)];
        let end = match find_end(b) {
            Some(e) => e,
            None if b.len() >= HEAD_MAX => return Some(Err(())),
            None => return None,
        };
        let mut h = Self {
            len: end as u16,
            ..Self::default()
        };
        let mut lines = b[..end].split(|&c| c == b'\n');
        let first = lines.next().unwrap_or(&[]);
        // "HTTP/1.x 200 OK" or Shoutcast's "ICY 200 OK"
        let mut words = first.split(|&c| c == b' ').filter(|w| !w.is_empty());
        let proto = words.next().unwrap_or(&[]);
        if !(proto.starts_with(b"HTTP/") || proto == b"ICY") {
            return Some(Err(()));
        }
        h.status = match words.next().and_then(|w| core::str::from_utf8(w).ok()) {
            Some(w) if w.len() == 3 => w.parse().unwrap_or(0),
            _ => return Some(Err(())),
        };
        let mut at = first.len() + 1;
        for line in lines {
            let start = at;
            at += line.len() + 1;
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let Some(c) = line.iter().position(|&x| x == b':') else {
                continue;
            };
            let key = &line[..c];
            let mut v0 = c + 1;
            while line.get(v0) == Some(&b' ') {
                v0 += 1;
            }
            let val = &line[v0..];
            let span = Some(((start + v0) as u16, (start + line.len()) as u16));
            if key.eq_ignore_ascii_case(b"icy-metaint") {
                h.metaint = core::str::from_utf8(val)
                    .ok()
                    .and_then(|v| v.trim().parse().ok())
                    .filter(|&n| n <= 1 << 20)
                    .unwrap_or(0);
            } else if key.eq_ignore_ascii_case(b"location") {
                h.location = span;
            } else if key.eq_ignore_ascii_case(b"icy-name")
                // LegacySync's PC says its name so (R940): an older OS
                // passes over it, and an older LegacySync says none
                || key.eq_ignore_ascii_case(b"x-pc")
            {
                h.name = span;
            } else if key.eq_ignore_ascii_case(b"content-type") {
                h.listing = listing(val);
            }
        }
        Some(Ok(h))
    }

    /// Whether the answer sends the stream elsewhere.
    #[must_use]
    pub const fn redirect(&self) -> bool {
        matches!(self.status, 301 | 302 | 303 | 307 | 308)
    }
}

/// Whether a `Content-Type` is a playlist (HLS's, M3U's, PLS's) or a page:
/// a body with no sound in it.
fn listing(v: &[u8]) -> bool {
    let t = v.split(|&c| c == b';').next().unwrap_or(&[]).trim_ascii();
    let has = |w: &[u8]| t.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w));
    has(b"mpegurl") || has(b"scpls") || has(b"text/html")
}

/// The end of a head (after its blank line, CRLF or a bare LF's), if it
/// has come.
fn find_end(b: &[u8]) -> Option<usize> {
    (0..b.len()).find_map(|i| {
        if b[i..].starts_with(b"\r\n\r\n") {
            Some(i + 4)
        } else if b[i..].starts_with(b"\n\n") {
            Some(i + 2)
        } else {
            None
        }
    })
}

/// A one-byte letter as Windows-1252 has it: Latin-1, and the curly quotes,
/// dashes and the like Windows' senders put where Latin-1 has controls. A
/// byte that means nothing there stays a control, left out.
fn old_letter(c: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}',
        '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}',
        '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}',
        '\u{178}',
    ];
    match c {
        0x80..=0x9F => HIGH[usize::from(c - 0x80)],
        _ => char::from(c),
    }
}

/// The ICY metadata taken out of a station's sound, in place.
#[derive(Clone, Copy, Debug)]
pub struct Icy {
    /// Sound bytes between blocks (0: none come).
    every: u32,
    /// Sound bytes before the next block's length byte.
    sound: u32,
    /// Metadata bytes still to come in the block being read.
    meta: u16,
    /// The block read so far (its first [`Self::BLOCK`] bytes: the
    /// title comes first).
    block: [u8; Self::BLOCK],
    block_n: u8,
    /// The song title as the station last named it.
    title: [u8; TITLE_MAX],
    title_n: u8,
    /// Whether the title changed since [`Self::title_changed`] was asked.
    changed: bool,
}

impl Icy {
    const BLOCK: usize = 160;

    /// A stream whose blocks come every `metaint` sound bytes (0: none).
    #[must_use]
    pub const fn new(metaint: u32) -> Self {
        Self {
            every: metaint,
            sound: metaint,
            meta: 0,
            block: [0; Self::BLOCK],
            block_n: 0,
            title: [0; TITLE_MAX],
            title_n: 0,
            changed: false,
        }
    }

    /// The metadata taken out of `b` (bytes as they came): the sound
    /// moved to its front, its length returned.
    pub fn strip(&mut self, b: &mut [u8]) -> usize {
        if self.every == 0 {
            return b.len();
        }
        let (mut r, mut w) = (0, 0);
        while r < b.len() {
            if self.meta > 0 {
                let n = usize::from(self.meta).min(b.len() - r);
                for &c in &b[r..r + n] {
                    if usize::from(self.block_n) < Self::BLOCK {
                        self.block[usize::from(self.block_n)] = c;
                        self.block_n += 1;
                    }
                }
                r += n;
                self.meta -= n as u16;
                if self.meta == 0 {
                    self.read_block();
                }
            } else if self.sound == 0 {
                // the length byte: 16 bytes a step
                self.meta = u16::from(b[r]) * 16;
                self.block_n = 0;
                r += 1;
                self.sound = self.every;
            } else {
                let n = (self.sound as usize).min(b.len() - r);
                b.copy_within(r..r + n, w);
                (r, w) = (r + n, w + n);
                self.sound -= n as u32;
            }
        }
        w
    }

    /// `StreamTitle='...';` from the block just read, whole characters.
    fn read_block(&mut self) {
        let b = &self.block[..usize::from(self.block_n)];
        let key = b"StreamTitle='";
        let Some(i) = b.windows(key.len()).position(|w| w == key) else {
            return;
        };
        let v = &b[i + key.len()..];
        let end = v
            .windows(2)
            .position(|w| w == b"';")
            .or_else(|| v.iter().rposition(|&c| c == b'\''))
            .unwrap_or(v.len());
        // its own script kept (R1013: Nightwave Plaza's Japanese titles
        // were cut to ASCII and read as "tapes -  $"): whole UTF-8
        // characters that fit, controls left out
        let cut = i + key.len() + end == Self::BLOCK;
        let mut v = &v[..end];
        let mut old = false;
        if let Err(e) = core::str::from_utf8(v) {
            // R1179: only a block longer than is kept ends amid a letter;
            // anything else that isn't UTF-8 is the old one-byte letters
            if cut && e.error_len().is_none() {
                v = &v[..e.valid_up_to()];
            } else {
                old = true;
            }
        }
        let mut t = [0u8; TITLE_MAX];
        let mut n = 0;
        let mut put = |c: char| {
            let mut four = [0u8; 4];
            let b = c.encode_utf8(&mut four).as_bytes();
            let fits = n + b.len() <= TITLE_MAX;
            if fits && !c.is_control() {
                t[n..n + b.len()].copy_from_slice(b);
                n += b.len();
            }
            fits
        };
        if old {
            let _ = v.iter().all(|&c| put(old_letter(c)));
        } else {
            let _ = core::str::from_utf8(v).unwrap_or("").chars().all(put);
        }
        if t[..n] != self.title[..usize::from(self.title_n)] {
            (self.title, self.title_n, self.changed) = (t, n as u8, true);
        }
    }

    /// The song title the station gave last ("" before one).
    #[must_use]
    pub fn title(&self) -> &[u8] {
        &self.title[..usize::from(self.title_n)]
    }

    /// Whether the title changed since this was last asked.
    pub fn title_changed(&mut self) -> bool {
        core::mem::take(&mut self.changed)
    }
}

// ---- the station's connection (R763; ADR-0041 S3c's sockets) ----------

use rp_net::stack::Sock;

/// Waits (ms): the name's answer, the connection and the answer's head;
/// the network's address, while Wi-Fi joins; sound, before a reconnect.
const LOOKUP_MS: u64 = 10_000;
const HEAD_MS: u64 = 10_000;
const LINK_MS: u64 = 20_000;
const QUIET_MS: u64 = 15_000;
/// How long LegacySync's answer on the home network is waited for (its call
/// goes out three times in it).
const FIND_MS: u64 = 500;
/// The same over the dock, counted from the call's going (R1033): the
/// relay waits 1.5 s for LegacySync's answer before it says none.
const DOCK_FIND_MS: u64 = 2_000;
/// How long the dock's call may wait for the relay pass to take it.
const DOCK_HOLD_MS: u64 = 8_000;
/// Times a dropped station is asked again, each after [`BACK_MS`] doubled
/// from the second (0, 1, 2, 4, 8, 16 s: ~31 s for it to come back). It was
/// 3 at once: R1012 (run today-0239, Nightwave Plaza behind nginx) went
/// quiet 3.2 s, reconnected, proved its name and was refused at once, the
/// gateway's answer while the station behind it starts again.
const RETRIES: u8 = 6;
/// The wait before the second try, doubled each try after.
const BACK_MS: u64 = 1_000;
/// A closed line's last bytes given this long to come out of the tunnel
/// (its worker deciphers a head in well under 100 ms on the X51v).
const LAST_MS: u64 = 1_500;
/// Station names kept.
const NAME_MAX: usize = 48;

/// Why a station isn't playing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Wi-Fi isn't connected.
    NoWifi,
    /// An `https://` station where there is no TLS, or one that sends on
    /// to a station without it.
    Secure,
    /// An `https://` station that couldn't prove its name.
    Untrusted,
    /// Not a URL that can be streamed.
    BadUrl,
    /// The name wasn't found.
    Lookup,
    /// The station never answered, or answered with something else.
    NoAnswer,
    /// The station refused (its HTTP status).
    Refused(u16),
    /// The stream stopped and didn't come back.
    Lost,
}

/// Where the station is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Now {
    /// None asked for.
    Idle,
    /// Looking up, connecting or waiting for the head.
    Connecting,
    /// Sound coming.
    Playing,
    /// Stopped, and why.
    Failed(Why),
}

#[derive(Clone, Copy)]
enum Phase {
    Idle,
    /// The URL taken; randomness and an address wanted to begin.
    /// `since`: when the wait for an address began (`None`: not yet).
    Want {
        since: Option<u64>,
    },
    /// LegacySync called on the home network (its connection's port and
    /// first sequence, once it answers).
    Find {
        since: u64,
        port: u16,
        iss: u32,
    },
    Lookup {
        since: u64,
        port: u16,
        iss: u32,
    },
    Head {
        sock: Sock,
        since: u64,
    },
    Body {
        sock: Sock,
        heard: u64,
    },
    Failed(Why),
}

/// A TLS connection under a station (`rp-tls`'s on the X51v), given and
/// asked for the bytes on the wire; it may take its time (no room while it
/// works).
pub trait Tunnel {
    /// Whether there is one at all.
    fn able(&self) -> bool;
    /// A new connection to `host`, any before dropped, its keys drawn from
    /// `seed` (fresh for each): whether it can be.
    fn start(&mut self, host: &str, seed: [u8; 32]) -> bool;
    /// The connection dropped.
    fn stop(&mut self);
    /// The bytes to send next.
    fn to_send(&mut self) -> &[u8];
    /// `n` of them sent.
    fn sent(&mut self, n: usize);
    /// Room for bytes received.
    fn room(&mut self) -> &mut [u8];
    /// `n` bytes put there.
    ///
    /// # Errors
    /// The connection is over.
    fn received(&mut self, n: usize) -> Result<(), Broken>;
    /// `data` sent through it: `false` until the server has proved itself.
    ///
    /// # Errors
    /// The connection is over.
    fn write(&mut self, data: &[u8]) -> Result<bool, Broken>;
    /// Plain bytes out of it.
    ///
    /// # Errors
    /// The connection is over.
    fn read(&mut self, out: &mut [u8]) -> Result<usize, Broken>;
}

/// A TLS alert's record (RFC 8446 5.1): as a server's very first byte, it
/// turned our hello down. A connection that only dropped, or one refused
/// after the server began, isn't that.
const REFUSAL: u8 = 21;

/// Why a [`Tunnel`] ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Broken {
    /// The server couldn't prove its name.
    Untrusted,
    /// Anything else.
    Lost,
}

/// No TLS: every `https://` station refused.
pub struct Plain;

impl Tunnel for Plain {
    fn able(&self) -> bool {
        false
    }
    fn start(&mut self, _: &str, _: [u8; 32]) -> bool {
        false
    }
    fn stop(&mut self) {}
    fn to_send(&mut self) -> &[u8] {
        &[]
    }
    fn sent(&mut self, _: usize) {}
    fn room(&mut self) -> &mut [u8] {
        &mut []
    }
    fn received(&mut self, _: usize) -> Result<(), Broken> {
        Err(Broken::Lost)
    }
    fn write(&mut self, _: &[u8]) -> Result<bool, Broken> {
        Err(Broken::Lost)
    }
    fn read(&mut self, _: &mut [u8]) -> Result<usize, Broken> {
        Err(Broken::Lost)
    }
}

/// A station's connection over its own sockets: `RX` bytes received
/// held (the OS's a second of sound), an `https://` one through `T`.
pub struct Station<const RX: usize, T: Tunnel = Plain, const TX: usize = 512> {
    net: crate::dock::Net<RX, TX>,
    tls: T,
    /// LegacySync's on the home network ([`crate::near`]).
    near: crate::near::Near,
    /// This connection goes through a tunnel: `near`'s, or `tls`.
    secure: bool,
    near_by: bool,
    /// LegacySync's by its address: `near`'s inside `tls`.
    inside: bool,
    /// The call's fresh number.
    called: [u8; rp_hublink::near::NONCE],
    /// LegacySync isn't on this network, or was and broke off as it opened:
    /// by its address this time.
    far: bool,
    /// R932: the dock's way failed (its call unanswered, its stream broken):
    /// the near call over Wi-Fi next, before the far way.
    aired: bool,
    /// R1033: when the dock's call was queued (a relay that never takes it
    /// is given up after [`DOCK_HOLD_MS`]).
    queued: u64,
    /// The next tunnel's seed.
    seed: [u8; 32],
    /// The request is still to be sent (it waits for the server's proof).
    unasked: bool,
    /// Why the tunnel ended, once it has.
    broken: Option<Broken>,
    /// When the line under the tunnel was first seen closed, its answer
    /// not whole yet.
    shut: Option<u64>,
    /// The first byte the server sent on this connection over TLS (its
    /// record's kind), 0 before any ([`REFUSAL`]).
    spoke: u8,
    /// A radio station Music plays ([`Station::radio`]): the only thing
    /// ever asked without TLS after a refusal.
    radio: bool,
    /// It went on without TLS, not yet said ([`Station::went_plain`]).
    plain: bool,
    phase: Phase,
    url: [u8; URL_MAX],
    url_n: usize,
    /// The answer's head as it comes, then the body's first bytes in it.
    head: [u8; HEAD_MAX],
    head_n: usize,
    /// The body bytes in `head` still to give (start).
    pend: usize,
    icy: Icy,
    name: [u8; NAME_MAX],
    name_n: usize,
    redirects: u8,
    retries: u8,
    /// No try before this (ms; [`BACK_MS`]).
    not_before: u64,
    /// Whether the link has an address.
    up: bool,
    /// Sound read since the last step (its time kept there).
    fresh: bool,
    /// What has come is read to its end, as far as the last read saw.
    dry: bool,
    /// Paused: the stream held, its quiet not counted.
    held: bool,
    /// Connections answered so far.
    links: u32,
    /// The network's web proxy, if it has one.
    proxy: Option<Proxy>,
    /// This connection goes to the proxy.
    via: bool,
    /// The proxy asked to `CONNECT`, its answer awaited.
    opening: bool,
}

impl<const RX: usize> Default for Station<RX> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const RX: usize> Station<RX> {
    /// No station, no address, no TLS.
    #[must_use]
    pub const fn new() -> Self {
        Self::with(Plain)
    }
}

/// The tunnel of one connection, borrowed from its station.
enum Way<'a> {
    One(&'a mut dyn Tunnel),
    Both(crate::near::Inside<'a>),
}

impl<'a> Way<'a> {
    fn get(&mut self) -> &mut (dyn Tunnel + 'a) {
        match self {
            Self::One(t) => &mut **t,
            Self::Both(t) => t,
        }
    }
}

/// The tunnel this connection goes through: the home network's, TLS, or
/// the first inside the second.
macro_rules! tunnel {
    ($s:expr) => {
        if $s.inside {
            Way::Both(crate::near::Inside {
                near: &mut $s.near,
                over: &mut $s.tls,
                nonce: $s.called,
            })
        } else if $s.near_by {
            Way::One(&mut $s.near)
        } else {
            Way::One(&mut $s.tls)
        }
    };
}

/// A station's fields at the start, one list for the value
/// ([`Station::with`]) and for the one made in its room ([`Station::make`]).
macro_rules! idle {
    (($($how:tt)*), $tls:expr, net: $($net:tt)*) => {
        rp_hal_mem::in_place!($($how)* Station {
            net: $($net)*,
            tls: $tls,
            near: crate::near::Near::new(),
            secure: false,
            near_by: false,
            inside: false,
            called: [0; rp_hublink::near::NONCE],
            far: false,
            aired: false,
            queued: 0,
            seed: [0; 32],
            unasked: false,
            broken: None,
            shut: None,
            spoke: 0,
            radio: false,
            plain: false,
            phase: Phase::Idle,
            url: [0; URL_MAX],
            url_n: 0,
            head: [0; HEAD_MAX],
            head_n: 0,
            pend: 0,
            icy: Icy::new(0),
            name: [0; NAME_MAX],
            name_n: 0,
            redirects: 0,
            retries: 0,
            not_before: 0,
            up: false,
            fresh: false,
            dry: false,
            held: false,
            links: 0,
            proxy: None,
            via: false,
            opening: false,
        })
    };
}

impl<const RX: usize, T: Tunnel, const TX: usize> Station<RX, T, TX> {
    /// No station, no address; `https://` through `tls`.
    #[must_use]
    pub const fn with(tls: T) -> Self {
        idle!((value), tls, net: crate::dock::Net::new([0; 6]))
    }

    /// [`Self::with`]'s made straight in `m`, its 16 KiB of what comes
    /// never on the stack (R1189: 17 KB of it under the main loop's frame);
    /// `second`: the side connection's ([`Self::side`]).
    pub fn make(m: &mut core::mem::MaybeUninit<Self>, tls: T, second: bool) -> &mut Self {
        idle!((m,), tls, net: @with |n| crate::dock::Net::make(n, [0; 6], second))
    }

    /// R1051: the side connection (covers and lists beside a playing
    /// station): the same client, its dock pipe the second.
    #[must_use]
    pub const fn side(tls: T) -> Self {
        let mut s = Self::with(tls);
        s.net = crate::dock::Net::second([0; 6]);
        s
    }

    /// R1051: whether this connection has TLS, or will once it connects
    /// (the device has one TLS session: the side connection waits for it,
    /// and gives it up to a station that wants it).
    #[must_use]
    pub fn wants_tls(&self) -> bool {
        // (LegacySync on the home network or over the dock has its own seal
        // and no TLS, whatever its address says: R1165's first run, in the
        // emulator, had its connection shut for it while LegacySync's stood)
        !matches!(self.phase, Phase::Idle | Phase::Failed(_))
            && !self.near_by
            && self.url().is_some_and(|u| u.secure)
    }

    /// Connections answered so far: one more each time the stream starts
    /// afresh ([`crate::hub`]).
    #[must_use]
    pub const fn connections(&self) -> u32 {
        self.links
    }

    /// H1: the dock's pipe ([`crate::dock`]), for the OS's relay pass.
    pub fn pipe(&mut self) -> &mut crate::dock::Pipe {
        &mut self.net.pipe
    }

    /// What the open stream's connection heard ([`rp_net::tcp::Heard`]);
    /// `afresh`: counted from now.
    pub fn heard(&mut self, afresh: bool) -> Option<rp_net::tcp::Heard> {
        let Phase::Body { sock, .. } = self.phase else {
            return None;
        };
        let mut t = self.net.tcp(sock)?;
        let h = t.heard();
        if afresh {
            t.heard_afresh();
        }
        Some(h)
    }

    /// `b` sent up the open stream, whole or not at all.
    pub fn tell(&mut self, b: &[u8]) -> bool {
        let Phase::Body { sock, .. } = self.phase else {
            return false;
        };
        if self.secure {
            if !tunnel!(self).get().to_send().is_empty() {
                self.carry(sock);
            }
            let sent = match tunnel!(self).get().write(b) {
                Ok(sent) => sent,
                Err(w) => {
                    self.broken.get_or_insert(w);
                    false
                }
            };
            self.carry(sock);
            return sent;
        }
        self.net
            .tcp(sock)
            .is_some_and(|mut t| t.room() >= b.len() && t.write(b) == b.len())
    }

    /// What was just opened goes over the air though the X51v is docked
    /// (R1165: Wi-Fi measured without moving it).
    pub const fn by_air(&mut self) {
        self.aired = true;
    }

    /// Whether this connection goes over the dock.
    #[must_use]
    pub const fn by_dock(&self) -> bool {
        self.net.dock
    }

    /// A station that failed asked afresh, as when it was opened (R1033:
    /// today-0245's failed for good, Music's asks after it unheard).
    pub fn revive(&mut self) {
        if let Phase::Failed(_) = self.phase {
            (self.retries, self.not_before, self.far, self.aired) = (0, 0, false, false);
            self.phase = Phase::Want { since: None };
        }
    }

    /// The connection dropped and asked again (what came wasn't what it
    /// should be).
    pub fn reconnect(&mut self) {
        if let Phase::Body { .. } = self.phase {
            self.dry = true;
            self.broken.get_or_insert(Broken::Lost);
        }
    }

    /// The link's address and lease (Wi-Fi up), or none (Wi-Fi down: the
    /// connection gone, the station asked again once the link is back).
    pub fn link(&mut self, mac: [u8; 6], lease: Option<rp_net::dhcp::Lease>) {
        self.net.set_mac(mac);
        self.net.set_lease(lease);
        self.up = lease.is_some();
        if lease.is_none()
            && let Phase::Find { .. }
            | Phase::Lookup { .. }
            | Phase::Head { .. }
            | Phase::Body { .. } = self.phase
        {
            self.drop_sock();
            self.phase = Phase::Want { since: None };
            // (the next network may be home)
            (self.far, self.aired) = (false, false);
        }
    }

    /// Whether LegacySync can be reached: the network has an address, or
    /// the dock's link is up (H1).
    #[must_use]
    pub const fn linked(&self) -> bool {
        // H1: the dock's link reaches LegacySync too
        self.up || self.net.pipe.docked
    }

    /// A payload from the link into the stack.
    pub fn input(&mut self, et: u16, p: &[u8], now: u64) {
        if self.up {
            self.net.input(et, p, now);
        }
    }

    /// The stack's next packet into `pkt`: its link address, type, length.
    pub fn poll(&mut self, now: u64, pkt: &mut [u8]) -> Option<([u8; 6], u16, usize)> {
        if self.up {
            self.net.poll(now, pkt)
        } else {
            None
        }
    }

    /// Whether a station is wanted or playing (the link serves the stack
    /// only then).
    #[must_use]
    pub fn active(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Failed(_))
    }

    /// The network's web proxy (`None`: none), for the connections after
    /// this one.
    pub fn set_proxy(&mut self, p: Option<Proxy>) {
        self.proxy = p;
    }

    /// Station `url` asked for, in place of any before.
    ///
    /// # Errors
    /// The URL can't be streamed.
    pub fn open(&mut self, url: &[u8]) -> Result<(), Why> {
        let s = core::str::from_utf8(url).map_err(|_| Why::BadUrl)?;
        let u = Url::parse(s).map_err(|_| Why::BadUrl)?;
        if u.secure && !self.tls.able() {
            return Err(Why::Secure);
        }
        self.drop_sock();
        let s = s.trim().as_bytes();
        self.url[..s.len()].copy_from_slice(s);
        (self.url_n, self.redirects, self.retries, self.name_n) = (s.len(), 0, 0, 0);
        self.not_before = 0;
        self.icy = Icy::new(0);
        (self.held, self.far, self.aired) = (false, false, false);
        self.radio = false;
        self.phase = Phase::Want { since: None };
        Ok(())
    }

    /// What was just opened is a radio station for Music, which may play
    /// without TLS if its server refuses it (R1084).
    pub const fn radio(&mut self) {
        self.radio = true;
    }

    /// Whether the station has just gone on without TLS, once each time:
    /// for the run's log (R1084).
    pub const fn went_plain(&mut self) -> bool {
        core::mem::replace(&mut self.plain, false)
    }

    /// The station stopped (its connection closed).
    pub fn close(&mut self) {
        self.drop_sock();
        self.phase = Phase::Idle;
    }

    /// Where the station is.
    #[must_use]
    pub fn now(&self) -> Now {
        match self.phase {
            Phase::Idle => Now::Idle,
            Phase::Want { .. } | Phase::Find { .. } | Phase::Lookup { .. } | Phase::Head { .. } => {
                Now::Connecting
            }
            Phase::Body { .. } => Now::Playing,
            Phase::Failed(w) => Now::Failed(w),
        }
    }

    /// The station's name (its `icy-name`) and the song title it gave
    /// last.
    #[must_use]
    pub fn names(&self) -> (&[u8], &[u8]) {
        (&self.name[..self.name_n], self.icy.title())
    }

    /// The way the connection goes (R940).
    #[must_use]
    pub const fn way(&self) -> rp_app::synced::Way {
        use rp_app::synced::Way;
        if self.net.dock {
            Way::Dock
        } else if self.near_by {
            Way::Home
        } else {
            Way::Far
        }
    }

    /// The station held (paused) or let go on: held, its quiet is no
    /// reason to reconnect.
    pub fn hold(&mut self, on: bool) {
        self.held = on;
    }

    /// The station's next sound into `out` (its metadata taken out): how
    /// much; 0 while none has come.
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        let Phase::Body { sock, .. } = self.phase else {
            return 0;
        };
        let mut n = 0;
        while n < out.len() {
            let got = if self.pend < self.head_n {
                let k = (self.head_n - self.pend).min(out.len() - n);
                out[n..n + k].copy_from_slice(&self.head[self.pend..self.pend + k]);
                self.pend += k;
                k
            } else {
                self.body(sock, &mut out[n..])
            };
            if got == 0 {
                break;
            }
            n += self.icy.strip(&mut out[n..n + got]);
        }
        self.fresh |= n > 0;
        // (a full answer: there may be more of it here)
        self.dry = n < out.len();
        n
    }

    /// The connection's next plain bytes into `out`.
    fn body(&mut self, sock: Sock, out: &mut [u8]) -> usize {
        if !self.secure {
            return self.net.tcp(sock).map_or(0, |mut t| t.read(out));
        }
        let mut more = true;
        for _ in 0..5 {
            match tunnel!(self).get().read(out) {
                Ok(0) => {}
                Ok(n) => return n,
                Err(w) => {
                    self.broken.get_or_insert(w);
                    return 0;
                }
            }
            if !more {
                break;
            }
            // (what came with the server's goodbye is read once more:
            // R1106)
            more = self.carry(sock);
        }
        0
    }

    /// Bytes moved between the socket and the tunnel, both ways: whether
    /// any came in.
    fn carry(&mut self, sock: Sock) -> bool {
        let Some(mut t) = self.net.tcp(sock) else {
            return false;
        };
        let mut way = tunnel!(self);
        let by = way.get();
        while !by.to_send().is_empty() {
            let n = t.write(by.to_send());
            if n == 0 {
                break;
            }
            by.sent(n);
        }
        let room = by.room();
        let n = if room.is_empty() { 0 } else { t.read(room) };
        if n > 0 && self.spoke == 0 {
            self.spoke = room[0];
        }
        if n > 0
            && let Err(w) = by.received(n)
        {
            self.broken.get_or_insert(w);
            return false;
        }
        self.dry &= n == 0;
        n > 0
    }

    fn drop_sock(&mut self) {
        if core::mem::take(&mut self.secure) {
            tunnel!(self).get().stop();
        }
        (self.near_by, self.inside, self.opening) = (false, false, false);
        self.net.hush();
        (self.unasked, self.broken, self.shut) = (false, None, None);
        if let Phase::Head { sock, .. } | Phase::Body { sock, .. } = self.phase {
            if let Some(mut t) = self.net.tcp(sock) {
                t.close();
            }
            self.net.release(sock);
        }
        (self.head_n, self.pend, self.dry) = (0, 0, false);
    }

    fn url(&self) -> Option<Url<'_>> {
        Url::parse(core::str::from_utf8(&self.url[..self.url_n]).ok()?).ok()
    }

    /// The key of the URL's LegacySync, which may be on this very network.
    /// Such a URL is never asked for in the clear: an `http://` one is the
    /// home network's alone.
    fn home_key(&self) -> Option<[u8; 32]> {
        let url = &self.url[..self.url_n];
        if TX > 512 {
            // (a plain stream's address names it after the key, R1165;
            // only a connection with room to send opens one)
            return rp_hublink::raw::key(url).filter(|_| crate::hub::is_hub(url));
        }
        let at = url.windows(8).position(|w| w == b"/link?k=")?;
        let key = <[u8; 32]>::try_from(&url[at + 8..]).ok()?;
        (crate::hub::is_hub(url) && key.iter().all(u8::is_ascii_hexdigit)).then_some(key)
    }

    fn fail(&mut self, why: Why) {
        self.drop_sock();
        self.phase = Phase::Failed(why);
    }

    /// The stream asked again, if retries are left (else `why`).
    fn again(&mut self, why: Why, now: u64) {
        if self.net.dock {
            // R932: the dock's way broke: over the air next, near first; with
            // no Wi-Fi the dock again (R1061: it never was, so the music
            // stayed off till the app asked anew)
            self.aired = self.up;
        } else {
            // (found here but not got through to: the long way, if it has one)
            self.far = self.near_by
                && matches!(self.phase, Phase::Head { .. })
                && self.url().is_some_and(|u| u.secure);
        }
        self.drop_sock();
        if self.retries < RETRIES {
            self.not_before = match self.retries {
                0 => now,
                n => now + (BACK_MS << (n - 1)),
            };
            self.retries += 1;
            self.phase = Phase::Want { since: Some(now) };
        } else {
            self.phase = Phase::Failed(why);
        }
    }

    /// The station moved on (the link's pass, each time round): the
    /// lookup, the connection, the head, a reconnect. `draw` gives fresh
    /// random bytes (ports, sequence, the lookup's ID and case) when it
    /// can.
    pub fn step(&mut self, now: u64, draw: Option<&mut dyn FnMut() -> [u8; 32]>) {
        match self.phase {
            Phase::Idle | Phase::Failed(_) => {}
            Phase::Want { .. } if now < self.not_before => {}
            Phase::Want { since } => {
                let since = since.unwrap_or(now);
                self.phase = Phase::Want { since: Some(since) };
                // H1: LegacySync over the dock's cable while docked (its
                // near call first, as on the home network); Wi-Fi away
                let dock =
                    self.net.pipe.docked && !self.far && !self.aired && self.home_key().is_some();
                // R1046 (2026-12-24, today-0263: the radio dead on the
                // dock, Wi-Fi off): an internet address with no Wi-Fi goes
                // over the dock, the relay dialing its host
                let dial = self.net.pipe.docked && !self.up && self.home_key().is_none();
                self.net.dock = dock || dial;
                if !self.up && !dock && !dial {
                    if now.saturating_sub(since) > LINK_MS {
                        self.fail(Why::NoWifi);
                    }
                    return;
                }
                let Some(d) = draw else { return };
                let b = d();
                self.seed = d();
                let w = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
                // ports from the dynamic range (RFC 6335), random
                let (dport, tport) = (49_152 | w(0) & 0x3FFF, 49_152 | w(2) & 0x3FFF);
                let iss = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
                let case =
                    u64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]);
                let Some(u) = self.url() else {
                    return self.fail(Why::BadUrl);
                };
                let (ip, port, secure) = (u.ipv4(), u.port, u.secure);
                let mut host = [0u8; HOST_MAX];
                let hl = u.host.len();
                host[..hl].copy_from_slice(u.host.as_bytes());
                if let Some(key) = self.home_key() {
                    if !self.far {
                        self.near.under(key);
                        self.called.copy_from_slice(&d()[..16]);
                        let call = rp_hublink::near::call(&self.called);
                        self.net.call(&call, dport, rp_hublink::near::PORT);
                        self.queued = now;
                        self.phase = Phase::Find {
                            since: now,
                            port: tport,
                            iss,
                        };
                        return;
                    }
                    if !secure {
                        return self.fail(Why::NoAnswer);
                    }
                    self.near.under(key);
                    self.called.copy_from_slice(&d()[..16]);
                }
                if dial {
                    self.via = false;
                    if !self.net.dial(&host[..hl]) {
                        return self.fail(Why::BadUrl);
                    }
                    return self.connect([0; 4], port, tport, iss, now);
                }
                // through the network's proxy, unless it's a host near by
                let direct = never_proxied(core::str::from_utf8(&host[..hl]).unwrap_or(""));
                let (ip, port, hl) = match self.proxy.filter(|_| !direct) {
                    Some(p) => {
                        let ph = p.host().as_bytes();
                        host[..ph.len()].copy_from_slice(ph);
                        self.via = true;
                        (ipv4_of(p.host()), p.port, ph.len())
                    }
                    None => {
                        self.via = false;
                        (ip, port, hl)
                    }
                };
                match ip {
                    Some(ip) => self.connect(ip, port, tport, iss, now),
                    None => {
                        let h = core::str::from_utf8(&host[..hl]).unwrap_or("");
                        match self.net.resolve(h, (w(16), case, dport)) {
                            Ok(()) => {
                                self.phase = Phase::Lookup {
                                    since: now,
                                    port: tport,
                                    iss,
                                };
                            }
                            Err(rp_net::stack::Error::NoServer) => self.fail(Why::NoWifi),
                            Err(_) => self.fail(Why::Lookup),
                        }
                    }
                }
            }
            // R1033 (today-0245): the dock's call waits for the relay pass
            // to take it (a question in flight, a forecast owed: seconds);
            // its clock starts when it goes, so a busy relay is not a
            // LegacySync that didn't answer
            Phase::Find { port, iss, .. }
                if self.net.dock
                    && self.net.pipe.unsent()
                    && now.saturating_sub(self.queued) < DOCK_HOLD_MS =>
            {
                self.phase = Phase::Find {
                    since: now,
                    port,
                    iss,
                };
            }
            Phase::Find { since, port, iss } => {
                if let Some((ip, m, n)) = self.net.heard()
                    && let Some(key) = self.home_key()
                    && let Some(to) = rp_hublink::near::answered(&key, &self.called, &m[..n])
                {
                    self.net.hush();
                    self.near_by = true;
                    self.connect(ip, to, port, iss, now);
                } else if now.saturating_sub(since)
                    > if self.net.dock { DOCK_FIND_MS } else { FIND_MS }
                {
                    self.net.hush();
                    // R932 (2026-12-21): the dock's call unanswered, the
                    // same near call over Wi-Fi next; only a call
                    // unanswered there too goes the far way (an `http://`
                    // home address has none)
                    if core::mem::take(&mut self.net.dock) {
                        self.aired = true;
                    } else {
                        self.far = true;
                    }
                    self.phase = Phase::Want { since: Some(now) };
                }
            }
            Phase::Lookup { since, port, iss } => match self.net.resolved() {
                Some(Ok(ip)) => {
                    let p = match self.proxy.filter(|_| self.via) {
                        Some(px) => px.port,
                        None => self.url().map_or(80, |u| u.port),
                    };
                    self.connect(ip, p, port, iss, now);
                }
                Some(Err(_)) => self.fail(Why::Lookup),
                None if now.saturating_sub(since) > LOOKUP_MS => self.fail(Why::Lookup),
                None => {}
            },
            Phase::Head { sock, since } => self.head(sock, since, now),
            Phase::Body { sock, heard } => {
                let heard = if core::mem::take(&mut self.fresh) || self.held {
                    now
                } else {
                    heard
                };
                self.phase = Phase::Body { sock, heard };
                if self.secure {
                    if !tunnel!(self).get().to_send().is_empty() {
                        self.carry(sock);
                    }
                    if self.broken == Some(Broken::Untrusted) {
                        return self.fail(Why::Untrusted);
                    }
                }
                // (what is here already is read to its end first: a page
                // whole in the tunnel, its server gone, was cut after its
                // first 2 KB and asked for again)
                let gone = self.dry
                    && (self.broken.is_some() || self.net.tcp(sock).is_none_or(|mut t| t.gone()));
                if gone || now.saturating_sub(heard) > QUIET_MS {
                    self.again(Why::Lost, now);
                }
            }
        }
    }

    // cold (parsing, setup): built small (H1 made room, ADR-0005)
    #[cfg_attr(target_os = "none", optimize(size))]
    fn connect(&mut self, ip: [u8; 4], port: u16, tport: u16, iss: u32, now: u64) {
        let Some(sock) = self.net.connect((ip, port), tport, iss) else {
            return self.fail(Why::NoWifi);
        };
        (self.head_n, self.pend) = (0, 0);
        (self.unasked, self.broken, self.spoke) = (true, None, 0);
        self.phase = Phase::Head { sock, since: now };
        let mut host = [0u8; HOST_MAX];
        let (secure, hl) = self.url().map_or((false, 0), |u| {
            host[..u.host.len()].copy_from_slice(u.host.as_bytes());
            (u.secure, u.host.len())
        });
        let secure = secure || self.near_by;
        self.secure = secure;
        self.inside = !self.near_by && self.home_key().is_some();
        let host = core::str::from_utf8(&host[..hl]).unwrap_or("");
        if secure && self.via && !self.near_by {
            // the proxy asked for a way through first, in the clear: it
            // learns the host and port, never the request
            let port = self.url().map_or(443, |u| u.port);
            let mut req = [0u8; 160];
            let n = connect_request(host, port, &mut req);
            let sent = n > 0 && self.net.tcp(sock).map_or(0, |mut t| t.write(&req[..n])) == n;
            (self.secure, self.opening, self.unasked) = (false, true, false);
            if !sent {
                self.fail(Why::BadUrl);
            }
            return;
        }
        let seed = core::mem::take(&mut self.seed);
        if secure && !tunnel!(self).get().start(host, seed) {
            return self.fail(Why::Secure);
        }
        self.ask(sock);
    }

    /// The proxy's answer to the `CONNECT`: once it says 200, TLS begins
    /// through it as if it were the server. Whether the head goes on.
    fn opened(&mut self, sock: Sock, since: u64, now: u64) -> bool {
        let Some(mut t) = self.net.tcp(sock) else {
            self.again(Why::NoAnswer, now);
            return false;
        };
        self.head_n += t.read(&mut self.head[self.head_n..]);
        let closed = self.net.tcp(sock).is_none_or(|mut t| t.gone());
        match Head::read(&self.head[..self.head_n]) {
            None if closed || now.saturating_sub(since) > HEAD_MS => {
                self.again(Why::NoAnswer, now);
                return false;
            }
            None => return false,
            Some(Err(())) => {
                self.fail(Why::NoAnswer);
                return false;
            }
            // (407: the proxy wants a sign-in)
            Some(Ok(h)) if h.status != 200 => {
                self.fail(Why::Refused(h.status));
                return false;
            }
            // nothing may come before the server's own first words
            Some(Ok(h)) if usize::from(h.len) != self.head_n => {
                self.fail(Why::NoAnswer);
                return false;
            }
            Some(Ok(_)) => {}
        }
        (self.opening, self.head_n, self.pend) = (false, 0, 0);
        (self.secure, self.unasked) = (true, true);
        let mut host = [0u8; HOST_MAX];
        let hl = self.url().map_or(0, |u| {
            host[..u.host.len()].copy_from_slice(u.host.as_bytes());
            u.host.len()
        });
        let seed = core::mem::take(&mut self.seed);
        if !tunnel!(self)
            .get()
            .start(core::str::from_utf8(&host[..hl]).unwrap_or(""), seed)
        {
            self.fail(Why::Secure);
            return false;
        }
        true
    }

    /// The request sent, once the way is open (a plain one at once).
    // cold (parsing, setup): built small (H1 made room, ADR-0005)
    #[cfg_attr(target_os = "none", optimize(size))]
    fn ask(&mut self, sock: Sock) {
        let mut req = [0u8; URL_MAX + 256];
        let proxied = self.via && !self.secure;
        let n = self.url().map_or(0, |u| u.request_via(&mut req, proxied));
        let sent = match self.secure {
            _ if n == 0 => false,
            true => match tunnel!(self).get().write(&req[..n]) {
                Ok(false) => return,
                Ok(true) => true,
                Err(w) => {
                    self.broken.get_or_insert(w);
                    return;
                }
            },
            false => self.net.tcp(sock).map_or(0, |mut t| t.write(&req[..n])) == n,
        };
        self.unasked = false;
        if !sent {
            self.fail(Why::BadUrl);
        }
    }

    /// Whether this address may be left for one without TLS (`to`): a
    /// radio station's only, never from LegacySync's or to it.
    fn may_go_plain(&self, to: &[u8]) -> bool {
        self.radio
            && !self.near_by
            && !crate::hub::is_hub(&self.url[..self.url_n])
            && !crate::hub::is_hub(to)
    }

    /// The station's address made its plain `http://` one, after its server refused our hello (R1084,
    /// 2026-12-24: servers with only the key exchange TLS 1.3 dropped, which play without TLS). Whether
    /// it has one: never LegacySync's (its key is in the address), never a port of its own (only 443
    /// has a known plain twin, 80), and never one with words after a `?` or a name before an `@`, which
    /// can be a listener's own key. A server that failed to prove its name never comes here.
    // cold: built small
    #[cfg_attr(target_os = "none", optimize(size))]
    fn unsecured(&mut self) -> bool {
        if !self.may_go_plain(b"") {
            return false;
        }
        let mut to = [0u8; URL_MAX];
        let n = match self.url() {
            Some(u)
                if u.secure
                    && u.port == 443
                    && !self.url[..self.url_n].contains(&b'?')
                    && !self.url[..self.url_n].contains(&b'@') =>
            {
                let mut n = 0;
                for part in ["http://", u.host, u.path] {
                    // (never longer than the `https://` one it came from,
                    // but for a path left off)
                    let Some(at) = to.get_mut(n..n + part.len()) else {
                        return false;
                    };
                    at.copy_from_slice(part.as_bytes());
                    n += part.len();
                }
                n
            }
            _ => return false,
        };
        (self.url, self.url_n, self.plain) = (to, n, true);
        true
    }

    fn head(&mut self, sock: Sock, since: u64, now: u64) {
        if self.opening && !self.opened(sock, since, now) {
            return;
        }
        if self.secure && self.unasked {
            while self.carry(sock) {}
            self.ask(sock);
            self.carry(sock);
        }
        let Some(mut t) = self.net.tcp(sock) else {
            return self.again(Why::NoAnswer, now);
        };
        if self.secure {
            let mut head = [0u8; 256];
            let room = (HEAD_MAX - self.head_n).min(head.len());
            let n = if self.unasked {
                0
            } else {
                self.body(sock, &mut head[..room])
            };
            self.head[self.head_n..self.head_n + n].copy_from_slice(&head[..n]);
            self.head_n += n;
            // R1106 (the X51v, today-0276: Dance Wave's 302 thrown away
            // three times, its server closing right after it): over only
            // once all it said is read
            let broken = self.broken.filter(|&b| n == 0 || b != Broken::Lost);
            match broken {
                Some(Broken::Untrusted) => return self.fail(Why::Untrusted),
                Some(Broken::Lost) if self.spoke == REFUSAL && self.unsecured() => {
                    self.drop_sock();
                    self.phase = Phase::Want { since: Some(now) };
                    return;
                }
                Some(Broken::Lost) => return self.again(Why::NoAnswer, now),
                None => {}
            }
        } else {
            self.head_n += t.read(&mut self.head[self.head_n..]);
        }
        let mut closed = self.net.tcp(sock).is_none_or(|mut t| t.gone());
        if self.secure {
            // (the line closed, its last bytes still being deciphered: the
            // tunnel says when it is over, or this long after)
            closed = closed && now.saturating_sub(*self.shut.get_or_insert(now)) > LAST_MS;
        }
        let h = match Head::read(&self.head[..self.head_n]) {
            None if closed => return self.again(Why::NoAnswer, now),
            None if now.saturating_sub(since) > HEAD_MS => return self.again(Why::NoAnswer, now),
            None => return,
            Some(Err(())) => return self.fail(Why::NoAnswer),
            Some(Ok(h)) => h,
        };
        if h.redirect() {
            let Some((s, e)) = h.location else {
                return self.fail(Why::NoAnswer);
            };
            let (s, e) = (usize::from(s), usize::from(e));
            // (R1060: never cut: a cut address is another's, its token
            // broken; one too long is said as such)
            if e - s > URL_MAX {
                return self.fail(Why::BadUrl);
            }
            let mut to = [0u8; URL_MAX];
            let n = e - s;
            to[..n].copy_from_slice(&self.head[s..s + n]);
            let ok = core::str::from_utf8(&to[..n]).ok().map(Url::parse);
            return match ok {
                // Never from TLS to a server without it, but for a radio
                // station's sound: its own server, its name proved, says
                // where it plays (R1106; 2026-12-24, of R1084's). Never
                // LegacySync's, never a picture's.
                Some(Ok(u)) if self.secure && !u.secure && !self.may_go_plain(&to[..n]) => {
                    self.fail(Why::Secure);
                }
                Some(Ok(u)) if self.redirects < REDIRECTS => {
                    self.plain |= self.secure && !u.secure;
                    self.drop_sock();
                    self.url[..n].copy_from_slice(&to[..n]);
                    self.url_n = n;
                    self.redirects += 1;
                    self.phase = Phase::Want { since: Some(now) };
                }
                _ => self.fail(Why::NoAnswer),
            };
        }
        // "try again shortly": a gateway whose station is starting again,
        // a busy or slow server (RFC 9110 15.5.9, 15.5.21 / RFC 6585 4)
        if matches!(h.status, 408 | 429 | 500 | 502 | 503 | 504) {
            return self.again(Why::Refused(h.status), now);
        }
        if h.status != 200 {
            return self.fail(Why::Refused(h.status));
        }
        // a playlist or a page: said as the server's (HTTP 415),
        // never fed to the decoder as silence
        if h.listing {
            return self.fail(Why::Refused(415));
        }
        if let Some((s, e)) = h.name {
            let v = &self.head[usize::from(s)..usize::from(e)];
            let mut k = 0;
            for &c in v {
                if k < NAME_MAX && (c.is_ascii_graphic() || c == b' ') {
                    self.name[k] = c;
                    k += 1;
                }
            }
            self.name_n = k;
        }
        self.icy = Icy::new(h.metaint);
        self.pend = usize::from(h.len);
        self.retries = 0;
        self.links = self.links.wrapping_add(1);
        self.phase = Phase::Body { sock, heard: now };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_checked() {
        let u = Url::parse("http://ice1.example.org:8000/groove.mp3?x=1").unwrap();
        assert_eq!(
            u,
            Url {
                secure: false,
                host: "ice1.example.org",
                port: 8000,
                path: "/groove.mp3?x=1"
            }
        );
        assert_eq!(Url::parse("example.org").unwrap().path, "/");
        assert_eq!(Url::parse("HTTP://example.org/a").unwrap().port, 80);
        let u = Url::parse("HTTPS://example.org/a").unwrap();
        assert_eq!(
            (u.secure, u.host, u.port, u.path),
            (true, "example.org", 443, "/a")
        );
        assert_eq!(Url::parse("https://example.org:8443/").unwrap().port, 8443);
        assert_eq!(Url::parse("ftp://example.org/"), Err(Bad::NotHttp));
        for bad in [
            "http://exa mple.org/",
            "http://example.org/a b",
            "http://example.org:0/",
            "http://example.org:70000/",
            "http://example.org:+80/",
            "http://-x.org/",
            "http:///path",
            "http://example.org/\"x",
            "",
        ] {
            assert_eq!(Url::parse(bad), Err(Bad::Form), "{bad}");
        }
        let long = std::format!("http://example.org/{}", "a".repeat(URL_MAX));
        assert_eq!(Url::parse(&long), Err(Bad::Form));
        assert_eq!(
            Url::parse("http://10.0.0.7:8000/").unwrap().ipv4(),
            Some([10, 0, 0, 7])
        );
        assert_eq!(Url::parse("http://10.0.0.700/").unwrap().ipv4(), None);
        assert_eq!(Url::parse("http://1.2.3/").unwrap().ipv4(), None);
    }

    #[test]
    fn the_request_asks_for_titles_and_never_chunks() {
        let u = Url::parse("http://example.org:8000/live").unwrap();
        let mut out = [0u8; 256];
        let n = u.request(&mut out);
        let r = core::str::from_utf8(&out[..n]).unwrap();
        assert!(r.starts_with("GET /live HTTP/1.0\r\nHost: example.org\r\n"));
        assert!(r.contains("Icy-MetaData: 1\r\n"));
        assert!(r.ends_with("\r\n\r\n"));
        assert_eq!(u.request(&mut [0u8; 20]), 0);
    }

    #[test]
    fn heads_are_read_and_bounded() {
        let a = b"ICY 200 OK\r\nicy-name: Groove Radio\r\nicy-metaint:16000\r\n\r\n\xFF\xFB";
        let h = Head::read(a).unwrap().unwrap();
        assert_eq!(
            (h.status, h.metaint, usize::from(h.len)),
            (200, 16000, a.len() - 2)
        );
        let (s, e) = h.name.unwrap();
        assert_eq!(&a[usize::from(s)..usize::from(e)], b"Groove Radio");
        let r = b"HTTP/1.1 302 Found\nLocation: http://b.example.org/x\n\n";
        let h = Head::read(r).unwrap().unwrap();
        assert!(h.redirect());
        let (s, e) = h.location.unwrap();
        assert_eq!(
            &r[usize::from(s)..usize::from(e)],
            b"http://b.example.org/x"
        );
        assert_eq!(Head::read(b"HTTP/1.0 200 OK\r\nX: y\r\n"), None);
        assert_eq!(Head::read(b"SSH-2.0 hello\r\n\r\n"), Some(Err(())));
        assert_eq!(Head::read(&[b'a'; HEAD_MAX + 5]), Some(Err(())));
        // a metaint past reason is none
        let h = Head::read(b"ICY 200 OK\r\nicy-metaint: 99999999999\r\n\r\n")
            .unwrap()
            .unwrap();
        assert_eq!(h.metaint, 0);
    }

    #[test]
    fn icy_blocks_leave_the_sound_whole_in_any_pieces() {
        let every = 50u32;
        let mut wire = std::vec::Vec::new();
        let mut sound = std::vec::Vec::new();
        for k in 0..6u8 {
            let s: std::vec::Vec<u8> = (0..every)
                .map(|i| (i as u8).wrapping_mul(7).wrapping_add(k))
                .collect();
            wire.extend_from_slice(&s);
            sound.extend_from_slice(&s);
            if k == 2 {
                let mut m = b"StreamTitle='Artist - Song\x01';StreamUrl='';".to_vec();
                m.resize(m.len().div_ceil(16) * 16, 0);
                wire.push((m.len() / 16) as u8);
                wire.extend_from_slice(&m);
            } else {
                wire.push(0);
            }
        }
        for piece in [1usize, 3, 17, 51, 1000] {
            let mut icy = Icy::new(every);
            let mut got = std::vec::Vec::new();
            for c in wire.chunks(piece) {
                let mut b = c.to_vec();
                let n = icy.strip(&mut b);
                got.extend_from_slice(&b[..n]);
            }
            assert_eq!(got, sound, "pieces of {piece}");
            assert_eq!(icy.title(), b"Artist - Song");
            assert!(icy.title_changed());
            assert!(!icy.title_changed());
        }
        // no metadata: the bytes as they are
        let mut icy = Icy::new(0);
        let mut b = *b"abc";
        assert_eq!(icy.strip(&mut b), 3);
    }

    /// R1013 (run today-0239, Nightwave Plaza): a title in its own script
    /// kept whole, as the station sent it (it was cut to ASCII: "tapes -
    /// $"); one too long cut between characters, never inside one.
    #[test]
    fn a_station_s_title_keeps_its_own_script() {
        let title = |t: &[u8]| {
            let mut m = b"StreamTitle='".to_vec();
            m.extend_from_slice(t);
            m.extend_from_slice(b"';");
            m.resize(m.len().div_ceil(16) * 16, 0);
            let mut wire = std::vec![0u8; 8];
            wire.push((m.len() / 16) as u8);
            wire.extend_from_slice(&m);
            let mut icy = Icy::new(8);
            icy.strip(&mut wire);
            icy.title().to_vec()
        };
        let plaza = "Mercury.wmv - MERCURY BUBBLES BLAST/返品不可";
        assert_eq!(title(plaza.as_bytes()), plaza.as_bytes());
        let long = "テープ".repeat(40);
        let got = title(long.as_bytes());
        assert!(got.len() <= TITLE_MAX && got.len() > TITLE_MAX - 3);
        assert!(core::str::from_utf8(&got).is_ok(), "whole characters");
        // R1179: the old one-byte letters, one at the end too (where it
        // reads as a UTF-8 letter cut short), and Windows' own quotes
        assert_eq!(title(b"Bj\xF6rk - J\xF3ga"), "Björk - Jóga".as_bytes());
        assert_eq!(title(b"Caf\xE9"), "Café".as_bytes());
        assert_eq!(title(b"Don\x92t Stop \x96 1"), "Don’t Stop – 1".as_bytes());
        let long = title(&[0xE9; 140]);
        assert_eq!(long, "é".repeat(TITLE_MAX / 2).as_bytes());
        // every byte alone and doubled: never half a letter
        for c in 0..=255u8 {
            assert!(core::str::from_utf8(&title(&[c, c])).is_ok(), "{c:#x}");
        }
    }

    // ---- the station end to end, against a hand-made network --------

    use rp_net::arp::{self, Arp};
    use rp_net::tcp::{self, flag};
    use rp_net::{dhcp::Lease, ethertype, fold, ip, sum};
    use std::vec::Vec;

    const MAC: [u8; 6] = [2, 0x52, 0, 0, 0, 9];
    const ME: [u8; 4] = [192, 168, 80, 23];
    const GW: [u8; 4] = [192, 168, 80, 1];
    const GW_MAC: [u8; 6] = [2, 0x47, 0x57, 0, 0, 1];
    const FAR: [u8; 4] = [93, 184, 216, 34];
    const SISS: u32 = 7_000;

    fn lease() -> Lease {
        Lease {
            addr: ME,
            mask: [255, 255, 255, 0],
            router: Some(GW),
            dns: [Some(GW), None],
            server: GW,
            secs: 3600,
            t1: 1800,
            t2: 3150,
        }
    }

    /// The network: the router (also the name server) and the station
    /// behind it, answering what the device sends.
    struct Net {
        /// LegacySync on this network, by its key; its reply may go as it
        /// is; the calls heard.
        home: Option<String>,
        open: bool,
        called: usize,
        /// The station's answers to the request, the head and body.
        reply: Vec<u8>,
        /// What the device asked for, its request.
        asked: Vec<u8>,
        /// Our port, its next sequence.
        port: u16,
        next: u32,
        /// Answer the name, or say it's missing.
        name_found: bool,
        /// Close after the reply.
        fin: bool,
        sent: usize,
        acked_syn: bool,
        /// Over the test's tunnel.
        tunnel: bool,
        /// A proxy: its answer to the `CONNECT` (the reply's first bytes)
        /// before the tunnel; 0: none.
        connect_reply: usize,
        /// The port dialed.
        dialed: u16,
        /// Connections made.
        syns: usize,
    }

    std::thread_local! {
        /// The port the far end answers from (the one dialed).
        static FROM: core::cell::Cell<u16> = const { core::cell::Cell::new(80) };
    }

    fn seg(dport: u16, (seq, ack, flags): (u32, u32, u8), data: &[u8]) -> Vec<u8> {
        let tl = tcp::TCP_HEADER + data.len();
        let mut b = std::vec![0u8; ip::HEADER + tl];
        ip::header(&mut b, (FAR, ME), tcp::PROTO, 9, tl);
        let t = &mut b[ip::HEADER..];
        t[0..2].copy_from_slice(&FROM.with(core::cell::Cell::get).to_be_bytes());
        t[2..4].copy_from_slice(&dport.to_be_bytes());
        t[4..8].copy_from_slice(&seq.to_be_bytes());
        t[8..12].copy_from_slice(&ack.to_be_bytes());
        t[12] = 5 << 4;
        t[13] = flags;
        t[14..16].copy_from_slice(&60_000u16.to_be_bytes());
        t[tcp::TCP_HEADER..].copy_from_slice(data);
        let mut ph = [0u8; 12];
        ph[..4].copy_from_slice(&FAR);
        ph[4..8].copy_from_slice(&ME);
        ph[9] = tcp::PROTO;
        ph[10..12].copy_from_slice(&(tl as u16).to_be_bytes());
        let c = fold(sum(sum(0, &ph), t));
        t[16..18].copy_from_slice(&c.to_be_bytes());
        b
    }

    const HELLO: &[u8] = b"HELLO";
    const PROOF: &[u8] = b"PROOF";

    fn xor(b: &[u8]) -> Vec<u8> {
        b.iter().map(|c| c ^ 0x5A).collect()
    }

    /// A tunnel as plain as can be: a hello, a proof, then every byte
    /// changed; a wrong proof is no proof.
    #[derive(Default)]
    struct Toy {
        out: Vec<u8>,
        held: Vec<u8>,
        room: Vec<u8>,
        proved: bool,
        starts: u32,
        /// Reads before what came is deciphered (its worker's time).
        late: u32,
        wait: u32,
        /// What it takes at once (0: 300 bytes); the X51v's takes a whole
        /// record, 16 KB.
        takes: usize,
    }

    impl Tunnel for Toy {
        fn able(&self) -> bool {
            true
        }
        fn start(&mut self, host: &str, seed: [u8; 32]) -> bool {
            assert!(host.ends_with(".example.org"), "{host}");
            assert_ne!(seed, [0; 32], "a fresh seed");
            *self = Self {
                out: HELLO.to_vec(),
                room: std::vec![0; if self.takes == 0 { 300 } else { self.takes }],
                takes: self.takes,
                starts: self.starts + 1,
                late: self.late,
                wait: self.late,
                ..Self::default()
            };
            true
        }
        fn stop(&mut self) {
            (self.out, self.held, self.proved) = (Vec::new(), Vec::new(), false);
        }
        fn to_send(&mut self) -> &[u8] {
            &self.out
        }
        fn sent(&mut self, n: usize) {
            self.out.drain(..n);
        }
        fn room(&mut self) -> &mut [u8] {
            &mut self.room
        }
        fn received(&mut self, n: usize) -> Result<(), Broken> {
            self.held.extend_from_slice(&self.room[..n]);
            if !self.proved && self.held[0] == REFUSAL {
                return Err(Broken::Lost);
            }
            if !self.proved && self.held.len() >= PROOF.len() {
                if !self.held.starts_with(PROOF) {
                    return Err(Broken::Untrusted);
                }
                self.held.drain(..PROOF.len());
                self.proved = true;
            }
            Ok(())
        }
        fn write(&mut self, data: &[u8]) -> Result<bool, Broken> {
            if self.proved {
                self.out.extend_from_slice(&xor(data));
            }
            Ok(self.proved)
        }
        fn read(&mut self, out: &mut [u8]) -> Result<usize, Broken> {
            if !self.proved || self.held.is_empty() {
                return Ok(0);
            }
            if self.wait > 0 {
                self.wait -= 1;
                return Ok(0);
            }
            let n = self.held.len().min(out.len());
            let plain: Vec<u8> = xor(&self.held[..n]);
            out[..n].copy_from_slice(&plain);
            self.held.drain(..n);
            Ok(n)
        }
    }

    /// The hub's station over TLS: the request only after the server's
    /// proof and never in the clear, the sound whole; a server without the
    /// proof refused as that, not asked again; never sent on from TLS to a
    /// station without it.
    #[test]
    fn a_station_over_tls_asks_only_a_server_that_proved_its_name() {
        let run = |proof: &[u8], body: &[u8], rounds: u64| {
            let mut net = Net::new(&[proof, &xor(body)].concat());
            net.tunnel = true;
            let mut st = Station::<8192, Toy>::with(Toy::default());
            st.link(MAC, Some(lease()));
            st.open(b"https://hub.example.org:80/spotify?k=secret")
                .unwrap();
            let (mut got, mut buf) = (Vec::new(), [0u8; 700]);
            for t in 0..rounds {
                net.round(&mut st, t * 10);
                let n = st.read(&mut buf);
                got.extend_from_slice(&buf[..n]);
            }
            (got, st, net)
        };
        let sound: Vec<u8> = (0..9000u32).map(|i| (i * 7 % 251) as u8).collect();
        let reply = [&b"HTTP/1.0 200 OK\r\n\r\n"[..], &sound].concat();
        let (got, st, net) = run(PROOF, &reply, 300);
        assert!(
            got == sound,
            "{} of {} bytes, {:?}, asked {:?}",
            got.len(),
            sound.len(),
            st.now(),
            net.asked
        );
        assert_eq!(st.now(), Now::Playing);
        let asked = xor(&net.asked[HELLO.len()..]);
        assert!(asked.starts_with(b"GET /spotify?k=secret HTTP/1.0\r\n"));
        assert!(
            !net.asked.windows(6).any(|w| w == b"secret"),
            "in the clear"
        );
        let (got, st, net) = run(b"PR00F", &reply, 300);
        assert_eq!((got.len(), st.now()), (0, Now::Failed(Why::Untrusted)));
        assert_eq!(net.asked, HELLO, "nothing asked of it");
        let away = b"HTTP/1.0 302 Found\r\nLocation: http://hub.example.org/\r\n\r\n";
        assert_eq!(run(PROOF, away, 300).1.now(), Now::Failed(Why::Secure));
    }

    /// Weather's hours never came: a short page over TLS is here whole, and
    /// its server gone, before a reader taking 2 KB a pass has had more than
    /// its first piece. What is here is read to its end before the
    /// connection counts as lost, in the clear and through the tunnel.
    #[test]
    fn a_short_page_is_read_whole_after_its_server_has_gone() {
        let page: Vec<u8> = (0..7031u32).map(|i| (i * 7 % 251) as u8).collect();
        let reply = [&b"HTTP/1.0 200 OK\r\n\r\n"[..], &page].concat();
        for tunnel in [false, true] {
            // (`first`: the pass the reader first comes)
            for first in [0, 40, 90] {
                let bytes = if tunnel {
                    [PROOF, &xor(&reply)].concat()
                } else {
                    reply.clone()
                };
                let mut net = Net::new(&bytes);
                (net.tunnel, net.fin) = (tunnel, true);
                let mut st = Station::<8192, Toy>::with(Toy {
                    takes: 16 * 1024,
                    ..Toy::default()
                });
                st.link(MAC, Some(lease()));
                st.open(if tunnel {
                    b"https://h.example.org:80/hours"
                } else {
                    b"http://h.example.org/hours"
                })
                .unwrap();
                let (mut got, mut buf) = (Vec::new(), [0u8; 2048]);
                for t in 0..200 {
                    net.round(&mut st, t * 10);
                    if t >= first && got.len() < page.len() {
                        let n = st.read(&mut buf);
                        got.extend_from_slice(&buf[..n]);
                    }
                    if got.len() == page.len() {
                        break;
                    }
                }
                assert_eq!((got.len(), net.syns), (page.len(), 1), "{tunnel} {first}");
                assert!(got == page, "{tunnel} {first}");
            }
        }
    }

    /// R1046 (2026-12-24, today-0263: the radio dead on the dock with Wi-Fi
    /// off): an internet station with no Wi-Fi is dialed over the dock (the
    /// relay connects to its host), never waiting on LegacySync.
    #[test]
    fn an_internet_station_with_no_wifi_is_dialed_over_the_dock() {
        let mut st = Station::<8192, Toy>::with(Toy::default());
        st.pipe().docked = true;
        st.open(b"http://radio.example:8000/live").unwrap();
        let mut d = || [7u8; 32];
        st.step(0, Some(&mut d));
        let mut q = [0u8; 600];
        let n = st.pipe().ask(&mut q, false).expect("the dial goes");
        assert_eq!(&q[..n], b"RPNET PIPE DIAL 8000 13\nradio.example");
        assert!(!matches!(st.now(), Now::Failed(_)), "{:?}", st.now());
        // opened: the request queued meanwhile goes next
        st.pipe().answered(true, b"");
        let n = st.pipe().ask(&mut q, false).expect("the request goes");
        let sent = &q[..n];
        assert!(sent.starts_with(b"RPNET PIPE DATA "), "{:?}", sent);
        assert!(sent.windows(9).any(|w| w == b"GET /live"), "{:?}", sent);
    }

    /// A station of 128 kbit/s over the dock, played 5 s, paused for `pause`
    /// ms, then played on 5 s, the shell's loop as it is (1 ms a pass with a
    /// question out, else 4; an answer 2 ms after its question). The
    /// server hangs up `ends` ms in.
    struct Paused {
        /// Questions in the pause, and its ms with one out.
        asks: u32,
        out_ms: u64,
        /// From the play to the next question with room, and to the first sound not
        /// here before it.
        ask_ms: Option<u64>,
        new_ms: Option<u64>,
        connections: u32,
        now: Now,
        /// The sound in its order, none lost.
        whole: bool,
        /// Heard after the play.
        after: usize,
    }

    fn paused(pause: u64, ends: Option<u64>) -> Paused {
        const HEAD: &[u8] = b"ICY 200 OK\r\ncontent-type:audio/mpeg\r\n\r\n";
        let mut st = Station::<8192, Toy>::with(Toy::default());
        st.pipe().docked = true;
        st.open(b"http://radio.example:8000/live").unwrap();
        let mut pace = crate::dock::Pace::new();
        let mut d = || [7u8; 32];
        let (from, to) = (5_000, 5_000 + pause);
        let (mut t, mut q, mut buf) = (0u64, [0u8; 8192], [0u8; 1024]);
        // the far end: open since, its bytes given; a question out since
        let (mut far, mut given): (Option<u64>, usize) = (None, 0);
        let mut out: Option<(u64, bool, Vec<u8>, bool)> = None;
        let (mut heard, mut next) = (0usize, 0usize);
        let mut dead = false;
        let mut r = Paused {
            asks: 0,
            out_ms: 0,
            ask_ms: None,
            new_ms: None,
            connections: 0,
            now: Now::Idle,
            whole: true,
            after: 0,
        };
        let (mut here, mut held_at) = (0, 0);
        while t < to + 5_000 {
            let held = (from..to).contains(&t);
            st.hold(held);
            st.step(t, Some(&mut d));
            if let Some((at, ok, b, data)) = out.take() {
                if t < at {
                    out = Some((at, ok, b, data));
                } else {
                    st.pipe().answered(ok, &b);
                    let behind = st.pipe().behind();
                    if ok {
                        pace.answered(b.len(), behind);
                    }
                }
            }
            if out.is_none() {
                let poll = pace.due(t);
                if let Some(n) = st.pipe().ask(&mut q, poll) {
                    pace.asked(t, !poll);
                    if held {
                        r.asks += 1;
                    }
                    let line = q[..n].split(|&c| c == b'\n').next().unwrap();
                    let line = std::str::from_utf8(line).unwrap().to_string();
                    let (ok, b) = if line.starts_with("RPNET PIPE DIAL") {
                        (far, given) = (Some(t), 0);
                        (true, Vec::new())
                    } else if line.starts_with("RPNET PIPE SHUT") {
                        far = None;
                        (true, Vec::new())
                    } else if let Some(since) = far {
                        let room: usize = line.rsplit(' ').next().unwrap().parse().unwrap();
                        if t >= to && room > 0 {
                            r.ask_ms.get_or_insert(t - to);
                        }
                        // (4 s at once, then as it plays; the PC's socket
                        // holds 64 KB, the server waits past it)
                        let most = ends.filter(|_| !dead).map_or(t, |e| t.min(e));
                        // (hung up on: what the socket held then is the last)
                        let last = |made: usize| match ends {
                            Some(e) if !dead && t >= e => made.min(held_at + 64 * 1024),
                            _ => made,
                        };
                        let made =
                            last(HEAD.len() + 64_000 + (most.saturating_sub(since) * 16) as usize);
                        let k = (made - given).min(64 * 1024).min(room);
                        if k == 0 && room > 0 && ends.is_some_and(|e| !dead && t >= e) {
                            (far, dead) = (None, true);
                            (false, Vec::new())
                        } else {
                            let byte = |i: usize| {
                                HEAD.get(i)
                                    .copied()
                                    .unwrap_or(((i - HEAD.len().min(i)) % 251) as u8)
                            };
                            let b = (given..given + k).map(byte).collect();
                            given += k;
                            (true, b)
                        }
                    } else {
                        (false, Vec::new())
                    };
                    out = Some((t + 2, ok, b, true));
                }
            }
            if t >= from && here == 0 {
                here = given - HEAD.len();
            }
            if held {
                here = given - HEAD.len();
                held_at = given;
            } else {
                // the player's: as much as it plays, half a second ahead
                let played = if t < from { t } else { t - pause };
                let ahead = heard + 1024 <= played as usize * 16 + 8_000;
                let n = if ahead { st.read(&mut buf) } else { 0 };
                for &b in &buf[..n] {
                    if st.connections() == 1 {
                        r.whole &= b == (next % 251) as u8;
                        next += 1;
                    }
                }
                heard += n;
                if t >= to {
                    r.after += n;
                    if heard > here && n > 0 {
                        r.new_ms.get_or_insert(t - to);
                    }
                }
            }
            let step = if out.is_some() { 1 } else { 4 };
            if held && out.is_some() {
                r.out_ms += step;
            }
            t += step;
        }
        (r.connections, r.now) = (st.connections(), st.now());
        r
    }

    /// A station paused over the dock is let be: its room full, nothing is
    /// asked till there is room again, and then at once; after a long pause
    /// it plays on, or connects again if its server hung up meanwhile.
    #[test]
    fn a_paused_station_asks_the_dock_for_nothing() {
        for (what, pause, ends) in [
            ("a minute", 60_000, None),
            ("two minutes", 120_000, None),
            ("two minutes, hung up on", 120_000, Some(60_000)),
        ] {
            let r = paused(pause, ends);
            std::eprintln!(
                "{what}: {} asks, one out for {} of {pause} ms; played on: asked after {:?} ms, new sound after {:?} ms, {} bytes in 5 s, {} connections, {:?}",
                r.asks,
                r.out_ms,
                r.ask_ms,
                r.new_ms,
                r.after,
                r.connections,
                r.now
            );
            assert!(r.whole, "{what}: sound lost or doubled");
            assert_eq!(r.now, Now::Playing, "{what}");
            assert!(
                (70_000..90_000).contains(&r.after),
                "{what}: {} bytes",
                r.after
            );
            assert_eq!(r.connections, if ends.is_some() { 2 } else { 1 }, "{what}");
            assert!(r.asks <= 2, "{what}: {} asks in the pause", r.asks);
            assert!(r.ask_ms.is_some_and(|m| m <= 8), "{what}: {:?}", r.ask_ms);
        }
    }

    /// R1167: a station stopped over the dock, whatever ms its question is
    /// out: the PC is told, so it lets the station go too.
    #[test]
    fn a_station_stopped_over_the_dock_is_let_go_by_the_pc() {
        let mut untold = 0;
        for turn in 0..40u64 {
            let mut st = Station::<8192, Toy>::with(Toy::default());
            st.pipe().docked = true;
            st.open(b"http://one.example/live").unwrap();
            let mut d = || [7u8; 32];
            let (mut q, mut buf) = ([0u8; 8192], [0u8; 1024]);
            // the question out: due when, its answer
            let mut out: Option<(u64, Vec<u8>)> = None;
            let (mut open, mut head) = (false, false);
            for t in 0..1_000 {
                if t == 200 + turn {
                    assert!(open && st.now() == Now::Playing);
                    st.close();
                }
                st.step(t, Some(&mut d));
                if let Some((_, b)) = out.take_if(|o| t >= o.0) {
                    st.pipe().answered(true, &b);
                }
                if out.is_none()
                    && let Some(n) = st.pipe().ask(&mut q, true)
                {
                    let mut b = Vec::new();
                    if q[..n].starts_with(b"RPNET PIPE DIAL") {
                        open = true;
                    } else if q[..n].starts_with(b"RPNET PIPE SHUT") {
                        open = false;
                    } else if head {
                        b = vec![5; 32];
                    } else {
                        head = true;
                        b = b"ICY 200 OK\r\ncontent-type:audio/mpeg\r\n\r\n".to_vec();
                    }
                    // (a round trip over the cable: 7 ms)
                    out = Some((t + 7, b));
                }
                let _ = st.read(&mut buf);
            }
            untold += u32::from(open);
        }
        assert_eq!(untold, 0, "of 40 stops, the PC never told");
    }

    /// R1084 (2026-12-24, kit 13): a station whose server turns our hello
    /// down is asked at its plain address, once and at once; LegacySync's
    /// never is, nor a port of its own, a connection that only dropped or a
    /// server with a false proof.
    #[test]
    fn a_station_that_refuses_our_hello_plays_without_tls() {
        let run = |url: &str, first: &[u8], radio: bool| {
            let mut st = Station::<8192, Toy>::with(Toy::default());
            st.pipe().docked = true;
            st.open(url.as_bytes()).unwrap();
            if radio {
                st.radio();
            }
            let mut d = || [7u8; 32];
            let (mut q, mut sent) = ([0u8; 2048], Vec::new());
            let mut dials = 0;
            for ms in 0..60 {
                st.step(ms * 10, Some(&mut d));
                if let Some(n) = st.pipe().ask(&mut q, true) {
                    let dial = q.starts_with(b"RPNET PIPE DIAL");
                    dials += u32::from(dial);
                    sent.extend_from_slice(&q[..n]);
                    // (the first server's first words, after our hello)
                    let hello = !dial && dials == 1;
                    st.pipe().answered(true, if hello { first } else { b"" });
                }
            }
            (String::from_utf8_lossy(&sent).into_owned(), st.now())
        };
        let alert = [REFUSAL, 3, 3, 0, 2, 2, 40];
        for url in [
            "https://radio.example.org/live",
            "https://radio.example.org:443/live",
        ] {
            let (sent, now) = run(url, &alert, true);
            assert!(sent.contains("RPNET PIPE DIAL 443 "), "{sent}");
            assert!(sent.contains("RPNET PIPE DIAL 80 "), "{sent}");
            assert!(sent.contains("GET /live HTTP/1.0"), "{sent}");
            assert_eq!(now, Now::Connecting);
        }
        for (url, first, radio) in [
            ("https://hub.example.org/link?k=secret", &alert[..], true),
            ("https://radio.example.org:8443/live", &alert, true),
            ("https://radio.example.org/live?token=secret", &alert, true),
            ("https://covers.example.org/a.jpg", &alert, false),
            ("https://radio.example.org/live", b"PR00F", true),
            ("https://radio.example.org/live", b"", true),
        ] {
            let (sent, _) = run(url, first, radio);
            assert!(!sent.contains("DIAL 80 "), "{url}: {sent}");
            assert!(!sent.contains("GET "), "{url}: {sent}");
        }
    }

    /// R1106 (the X51v, today-0276: Dance Wave and Radio Iran International
    /// silent): a secure station's server says, at a plain address, and
    /// closes at once: its words are read though the line is gone before
    /// they are deciphered, and followed once. Only a radio station's: a
    /// picture's, or LegacySync's, never leaves TLS.
    #[test]
    fn a_secure_station_sent_on_to_a_plain_one_plays() {
        let run = |url: &str, to: &str, radio: bool, late: u32| {
            let mut st = Station::<8192, Toy>::with(Toy {
                late,
                ..Toy::default()
            });
            st.pipe().docked = true;
            st.open(url.as_bytes()).unwrap();
            if radio {
                st.radio();
            }
            let head = format!(
                "HTTP/1.1 302 Found\r\nX: {}\r\nLocation: {to}\r\n\r\n<html>",
                "a".repeat(600)
            );
            let mut said = xor(head.as_bytes());
            let mut d = || [7u8; 32];
            let (mut q, mut sent, mut dials) = ([0u8; 2048], Vec::new(), Vec::new());
            for ms in 0..400 {
                st.step(ms * 10, Some(&mut d));
                let Some(n) = st.pipe().ask(&mut q, true) else {
                    continue;
                };
                let ask = q[..n].to_vec();
                sent.extend_from_slice(&ask);
                if ask.starts_with(b"RPNET PIPE DIAL") {
                    dials.push(String::from_utf8_lossy(&ask).into_owned());
                    st.pipe().answered(true, b"");
                } else if dials.len() > 1 {
                    st.pipe().answered(true, b"");
                } else if ask.windows(5).any(|w| w == HELLO) {
                    st.pipe().answered(true, PROOF);
                } else if said.is_empty() {
                    // all said: the line closed
                    st.pipe().answered(false, b"");
                } else {
                    let k = said.len().min(200);
                    let part: Vec<u8> = said.drain(..k).collect();
                    st.pipe().answered(true, &part);
                }
            }
            (dials, String::from_utf8_lossy(&sent).into_owned(), st.now())
        };
        let plain = "http://stream1.example.org:8080/dance.mp3";
        for late in [0, 1, 40] {
            let (dials, sent, now) = run("https://radio.example.org/dance.mp3", plain, true, late);
            assert_eq!(
                dials.len(),
                2,
                "{late}: asked once, then where it said: {dials:?}"
            );
            assert!(dials[1].contains("DIAL 8080 "), "{late}: {dials:?}");
            assert!(sent.contains("GET /dance.mp3 HTTP/1.0"), "{late}: {sent}");
            assert_eq!(now, Now::Connecting, "{late}");
        }
        for (url, to, radio) in [
            ("https://covers.example.org/a.jpg", plain, false),
            ("https://hub.example.org/link?k=secret", plain, true),
        ] {
            let (dials, sent, now) = run(url, to, radio, 1);
            assert_eq!(dials.len(), 1, "{url}: {dials:?}");
            assert!(!sent.contains("GET "), "{url}: {sent}");
            assert_eq!(now, Now::Failed(Why::Secure), "{url}");
        }
    }

    /// R1060 (2026-12-24; today-0269: zeno.fm's 302 carried a 303-byte
    /// address with a signed token, cut at the old 200, so the next server
    /// bounced the X51v on and the station failed): a redirect's long
    /// address is followed whole, its token asked of the next server
    /// intact.
    #[test]
    fn a_redirects_long_signed_address_is_followed_whole() {
        let mut st = Station::<8192, Toy>::with(Toy::default());
        st.pipe().docked = true;
        st.open(b"http://stream.zeno.example/v148h04dztzuv")
            .unwrap();
        let mut d = || [7u8; 32];
        st.step(0, Some(&mut d));
        let mut q = [0u8; 2048];
        st.pipe().ask(&mut q, false).expect("the dial");
        st.pipe().answered(true, b"");
        st.pipe().ask(&mut q, false).expect("the request");
        // a token as long as zeno's (303 bytes in all)
        let token = "e".repeat(260);
        let to = format!("http://stream-204.surfer.example/v148h04dztzuv?zt={token}");
        assert!(to.len() > 300, "{}", to.len());
        let head = format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\n\r\n");
        st.pipe().answered(true, head.as_bytes());
        let mut sent = std::vec::Vec::new();
        for ms in 1..40 {
            st.step(ms * 50, Some(&mut d));
            if let Some(n) = st.pipe().ask(&mut q, true) {
                sent.extend_from_slice(&q[..n]);
                st.pipe().answered(true, b"");
            }
        }
        let sent = std::string::String::from_utf8_lossy(&sent);
        assert!(
            sent.contains("stream-204.surfer.example"),
            "the next server dialed: {sent}"
        );
        assert!(
            sent.contains(&format!("GET /v148h04dztzuv?zt={token} HTTP/1.0")),
            "the token whole: {sent}"
        );
        assert!(!matches!(st.now(), Now::Failed(_)), "{:?}", st.now());
    }

    /// R1060: a station answering with a playlist (HLS the directory left
    /// unmarked) or a page is refused as "not a type this plays", never
    /// played as silence; sound of every kind still plays.
    #[test]
    fn a_playlist_or_a_page_is_refused_not_played_as_silence() {
        for (ty, list) in [
            ("application/vnd.apple.mpegurl", true),
            ("application/x-mpegURL", true),
            ("audio/x-scpls", true),
            ("text/html; charset=utf-8", true),
            ("audio/mpeg", false),
            ("audio/aacp", false),
            ("audio/aac", false),
            ("application/ogg", false),
        ] {
            let head = format!("HTTP/1.0 200 OK\r\nContent-Type: {ty}\r\n\r\n");
            let h = Head::read(head.as_bytes()).unwrap().unwrap();
            assert_eq!(h.listing, list, "{ty}");
        }
    }

    /// R932 (2026-12-21: Spotify said on the dock, the relay broken):
    /// docked, a dock call nobody answers is made again over Wi-Fi, never
    /// given up for want of the far way (a home `http://` address has none).
    #[test]
    fn a_dock_call_unanswered_goes_over_wifi_next() {
        const K: &str = "0123456789abcdef0123456789abcdef";
        let home = std::format!("http://legacysync/link?k={K}");
        let mut net = Net::new(b"");
        net.home = Some(K.into());
        let mut st = Station::<8192, Toy>::with(Toy::default());
        st.link(MAC, Some(lease()));
        st.pipe().docked = true;
        st.open(home.as_bytes()).unwrap();
        for t in 0..40 {
            net.round(&mut st, t * 10);
        }
        assert_eq!(net.called, 0, "the call went to the dock");
        // (a relay that never takes the call: given up after the hold and its 2 s)
        for t in 40..1300 {
            net.round(&mut st, t * 10);
        }
        assert!(net.called >= 1, "then over Wi-Fi");
        assert!(
            !matches!(st.now(), Now::Failed(_)),
            "not given up: {:?}",
            st.now()
        );
    }

    /// R1061 (`emu-radio`'s run with LegacySync's own server): docked with
    /// Wi-Fi off, a stream the PC closed is asked for over the dock again;
    /// with Wi-Fi there it goes over the air (R932).
    #[test]
    fn a_stream_lost_on_the_dock_comes_back_over_the_dock_with_no_wifi() {
        const K: &str = "0123456789abcdef0123456789abcdef";
        let home = std::format!("http://legacysync/link?k={K}");
        for wifi in [false, true] {
            let mut st = Station::<8192, Toy>::with(Toy::default());
            st.link(MAC, wifi.then(lease));
            st.pipe().docked = true;
            st.open(home.as_bytes()).unwrap();
            let mut draw = || [7u8; 32];
            let (mut q, mut t) = ([0u8; 600], 0);
            // the relay's next question, its line and body
            let mut next = |st: &mut Station<8192, Toy>| {
                for _ in 0..500 {
                    t += 10;
                    st.step(t, Some(&mut draw));
                    if let Some(n) = st.pipe().ask(&mut q, true) {
                        return q[..n].to_vec();
                    }
                }
                Vec::new()
            };
            let call = next(&mut st);
            assert!(call.starts_with(b"RPNET PIPE CALL "));
            let at = call.iter().position(|&c| c == b'\n').unwrap() + 1;
            let here = rp_hublink::near::answer(K.as_bytes(), &call[at..], 4000).unwrap();
            st.pipe().answered(true, &here);
            assert!(next(&mut st).starts_with(b"RPNET PIPE OPEN 4000"));
            st.pipe().answered(true, b"");
            assert!(next(&mut st).starts_with(b"RPNET PIPE DATA "));
            // the PC closed it
            st.pipe().answered(false, b"");
            let again = next(&mut st);
            assert_eq!(
                again.starts_with(b"RPNET PIPE CALL "),
                !wifi,
                "Wi-Fi {wifi}: {}, {:?}",
                String::from_utf8_lossy(&again),
                st.now()
            );
        }
    }

    /// R1033 (today-0245: the radio's pages never came on the dock): the
    /// dock's call held seconds by a busy relay pass is not a LegacySync
    /// that didn't answer, so it stays the dock's; and a station that
    /// failed is made again when asked.
    #[test]
    fn a_dock_call_held_by_a_busy_relay_stays_on_the_dock_and_a_failed_one_revives() {
        const K: &str = "0123456789abcdef0123456789abcdef";
        let home = std::format!("http://legacysync/link?k={K}");
        let mut net = Net::new(b"");
        net.home = Some(K.into());
        let mut st = Station::<8192, Toy>::with(Toy::default());
        st.link(MAC, Some(lease()));
        st.pipe().docked = true;
        st.open(home.as_bytes()).unwrap();
        for t in 0..300 {
            net.round(&mut st, t * 10);
        }
        assert_eq!(net.called, 0, "3 s held by the relay: still the dock's");
        // the relay takes it at last, and LegacySync answers in time
        let mut q = [0u8; 600];
        assert!(st.pipe().ask(&mut q, false).is_some(), "the call goes");
        for t in 300..450 {
            net.round(&mut st, t * 10);
        }
        assert_eq!(net.called, 0, "1.5 s after it went: still waited for");
        // failed for good, then asked: made again
        st.fail(Why::NoWifi);
        st.revive();
        assert_eq!(st.now(), Now::Connecting);
    }

    /// 2026-12-16. LegacySync called, proven and spoken to on this network,
    /// the key and the words never in the clear; one without the key not
    /// believed; nobody there: the URL's own address, if it has one that is
    /// secure, and an `http://` one never asked in the clear.
    #[test]
    fn legacysync_on_the_home_network_is_found_proven_and_spoken_to_sealed() {
        use rp_hublink::near;
        const K: &str = "0123456789abcdef0123456789abcdef";
        let home = std::format!("http://legacysync/link?k={K}");
        let away = std::format!("https://hub.example.org:80/link?k={K}");
        for url in [&home, &away] {
            let mut net = Net::new(b"");
            net.home = Some(K.into());
            let mut st = Station::<8192, Toy>::with(Toy::default());
            st.link(MAC, Some(lease()));
            st.open(url.as_bytes()).unwrap();
            let mut t = 0;
            let mut go = |net: &mut Net, st: &mut Station<8192, Toy>| {
                let (mut got, mut buf) = (Vec::new(), [0u8; 700]);
                for _ in 0..60 {
                    t += 10;
                    net.round(st, t);
                    let n = st.read(&mut buf);
                    got.extend_from_slice(&buf[..n]);
                }
                got
            };
            go(&mut net, &mut st);
            assert_eq!(net.asked.len(), near::HELLO, "{url}: waits for the PC's");
            let pc = [9; near::NONCE];
            let x = net.asked[6..].try_into().unwrap();
            let (mut up, mut down) = near::ways(K.as_bytes(), &x, &pc);
            net.reply.extend(pc);
            net.open = true;
            go(&mut net, &mut st);
            let mut asked = net.asked[near::HELLO..].to_vec();
            assert!(!asked.windows(8).any(|w| w == &K.as_bytes()[..8]));
            assert!(up.open(&mut asked));
            assert!(asked[2..].starts_with(std::format!("GET /link?k={K} HTTP").as_bytes()));
            let sound: Vec<u8> = (0..9000u32).map(|i| (i * 7 % 251) as u8).collect();
            let all = [&b"HTTP/1.1 200 OK\r\n\r\n"[..], &sound].concat();
            for c in all.chunks(near::FRAME) {
                let mut f = [&[0u8, 0][..], c, &[0; 16]].concat();
                assert_eq!(down.seal(&mut f, c.len()), f.len());
                net.reply.extend(f);
            }
            let mut got = go(&mut net, &mut st);
            got.extend(go(&mut net, &mut st));
            assert!(got == sound, "{} of {}", got.len(), sound.len());
            assert_eq!(st.now(), Now::Playing);
            assert!(!st.wants_tls(), "{url}: the one TLS session left free");
            let before = net.asked.len();
            assert!(st.tell(b"1 page l=songs&from=0\n"));
            go(&mut net, &mut st);
            let mut line = net.asked[before..].to_vec();
            assert!(up.open(&mut line) && line[2..].starts_with(b"1 page l=songs&from=0\n"));
            // a frame changed on the way: asked for again from the start
            let links = st.connections();
            net.reply.extend([5, 0]);
            net.reply.extend([0; 21]);
            net.home = None;
            go(&mut net, &mut st);
            assert!(
                st.now() != Now::Playing && st.connections() == links,
                "{url}"
            );
        }
        // a PC with another key, and none at all
        for who in [Some("another"), None] {
            for url in [&home, &away] {
                let mut net = Net::new(b"");
                net.home = who.map(Into::into);
                net.tunnel = true;
                let mut st = Station::<8192, Toy>::with(Toy::default());
                st.link(MAC, Some(lease()));
                st.open(url.as_bytes()).unwrap();
                for t in 0..80 {
                    net.round(&mut st, t * 10);
                }
                assert_eq!(net.called, 3);
                if url == &home {
                    assert_eq!(st.now(), Now::Failed(Why::NoAnswer));
                    assert!(net.asked.is_empty() && !net.acked_syn);
                } else {
                    assert_eq!(net.asked, HELLO, "the long way");
                }
            }
        }
    }

    /// Away from home (2026-12-25): nobody answers the call here, so the
    /// address's own server is asked over TLS, and what goes inside the
    /// TLS is sealed as at home: whoever ends the TLS never has the key, a
    /// word or a sound, and one without the key is not believed.
    #[test]
    fn legacysync_away_from_home_is_spoken_to_sealed_inside_tls() {
        use rp_hublink::near;
        const K: &str = "0123456789abcdef0123456789abcdef";
        let away = std::format!("https://hub.example.org:80/link?k={K}");
        for right in [true, false] {
            let mut net = Net::new(b"");
            (net.tunnel, net.open) = (true, true);
            let mut st = Station::<8192, Toy>::with(Toy::default());
            st.link(MAC, Some(lease()));
            st.open(away.as_bytes()).unwrap();
            let mut t = 0;
            let mut go = |net: &mut Net, st: &mut Station<8192, Toy>| {
                let (mut got, mut buf) = (Vec::new(), [0u8; 700]);
                for _ in 0..90 {
                    t += 10;
                    net.round(st, t);
                    let n = st.read(&mut buf);
                    got.extend_from_slice(&buf[..n]);
                }
                got
            };
            go(&mut net, &mut st);
            assert_eq!(net.asked, HELLO, "TLS first, nothing before its proof");
            assert!(st.wants_tls());
            net.reply.extend(PROOF);
            go(&mut net, &mut st);
            let hi = xor(&net.asked[HELLO.len()..]);
            assert!(hi.len() == near::HELLO && hi.starts_with(near::HI));
            let pc = [9; near::NONCE];
            let x = hi[6..].try_into().unwrap();
            let key = if right { K.as_bytes() } else { b"another" };
            let (mut up, mut down) = near::ways(key, &x, &pc);
            net.reply.extend(xor(&pc));
            go(&mut net, &mut st);
            let mut asked = xor(&net.asked[HELLO.len() + near::HELLO..]);
            assert!(!asked.windows(8).any(|w| w == &K.as_bytes()[..8]));
            assert_eq!(up.open(&mut asked), right);
            let mut frame = |b: &[u8]| {
                let mut f = [&[0u8, 0][..], b, &[0; 16]].concat();
                assert_eq!(down.seal(&mut f, b.len()), f.len());
                xor(&f)
            };
            let sound: Vec<u8> = (0..9000u32).map(|i| (i * 7 % 251) as u8).collect();
            let all = [&b"HTTP/1.1 200 OK\r\n\r\n"[..], &sound].concat();
            for c in all.chunks(near::FRAME) {
                net.reply.extend(frame(c));
            }
            let mut got = go(&mut net, &mut st);
            got.extend(go(&mut net, &mut st));
            if !right {
                assert!(got.is_empty() && st.now() != Now::Playing);
                continue;
            }
            assert!(asked[2..].starts_with(std::format!("GET /link?k={K} HTTP").as_bytes()));
            assert!(got == sound, "{} of {}", got.len(), sound.len());
            assert_eq!(st.now(), Now::Playing);
            assert!(st.wants_tls());
            let before = net.asked.len();
            assert!(st.tell(b"1 page l=songs&from=0\n"));
            go(&mut net, &mut st);
            let mut line = xor(&net.asked[before..]);
            assert!(up.open(&mut line) && line[2..].starts_with(b"1 page l=songs&from=0\n"));
        }
    }

    impl Net {
        fn new(reply: &[u8]) -> Self {
            Self {
                reply: reply.to_vec(),
                asked: Vec::new(),
                port: 0,
                next: 0,
                name_found: true,
                fin: false,
                sent: 0,
                acked_syn: false,
                tunnel: false,
                home: None,
                open: false,
                called: 0,
                connect_reply: 0,
                dialed: 0,
                syns: 0,
            }
        }

        /// How much of the reply may go: all once the request is whole; in
        /// the test's tunnel, its proof after the hello first.
        fn may(&self) -> usize {
            if self.open {
                return self.reply.len();
            }
            // a proxy: its answer once the CONNECT is whole, then as the
            // server would, on what came after it
            let (asked, base) = if self.connect_reply > 0 {
                match self.asked.windows(4).position(|w| w == b"\r\n\r\n") {
                    Some(e) => (&self.asked[e + 4..], self.connect_reply),
                    None => return 0,
                }
            } else {
                (&self.asked[..], 0)
            };
            if !self.tunnel {
                return if base > 0 || asked.windows(4).any(|w| w == b"\r\n\r\n") {
                    self.reply.len()
                } else {
                    0
                };
            }
            if asked.len() < HELLO.len() {
                base
            } else if asked.windows(4).any(|w| w == xor(b"\r\n\r\n")) {
                self.reply.len()
            } else {
                base + PROOF.len().min(self.reply.len() - base)
            }
        }

        /// One round: the device's packets answered, then the device moved
        /// on; the time passes by `dt` ms.
        fn round<T: Tunnel>(&mut self, st: &mut Station<8192, T>, now: u64) {
            let mut r = 0u8;
            let mut draw = || {
                r = r.wrapping_add(17);
                [r; 32]
            };
            st.step(now, Some(&mut draw));
            let mut pkt = [0u8; 1600];
            let mut back: Vec<(u16, Vec<u8>)> = Vec::new();
            while let Some((to, et, n)) = st.poll(now, &mut pkt) {
                let f = &pkt[..n];
                if et == ethertype::ARP {
                    let a = Arp::parse(f).unwrap();
                    assert_eq!(a.tpa, GW, "every hop is the router");
                    let mut b = std::vec![0u8; arp::LEN];
                    Arp {
                        op: 2,
                        sha: GW_MAC,
                        spa: GW,
                        tha: MAC,
                        tpa: ME,
                    }
                    .write(&mut b);
                    back.push((ethertype::ARP, b));
                    continue;
                }
                let p = ip::parse(f).unwrap();
                if p.dst == [255; 4] {
                    use rp_hublink::near;
                    assert_eq!(to, [0xFF; 6]);
                    let (sport, dport, q) = ip::parse_udp(&p).unwrap();
                    assert_eq!(dport, near::PORT);
                    self.called += 1;
                    if let Some(k) = &self.home {
                        let a = near::answer(k.as_bytes(), q, 80).unwrap();
                        let mut b = std::vec![0u8; 100];
                        let n = ip::udp(&mut b, (FAR, dport), (ME, sport), 4, &a).unwrap();
                        b.truncate(n);
                        back.push((ethertype::IPV4, b));
                    }
                    continue;
                }
                assert_eq!(to, GW_MAC);
                if p.proto == 17 {
                    let (sport, _, q) = ip::parse_udp(&p).unwrap();
                    let mut m = q.to_vec();
                    m[2] = 0x81;
                    m[3] = if self.name_found { 0x80 } else { 0x83 };
                    if self.name_found {
                        m[7] = 1;
                        m.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0x0E, 0x10, 0, 4]);
                        m.extend_from_slice(&FAR);
                    }
                    let mut b = std::vec![0u8; 1600];
                    let n = ip::udp(&mut b, (GW, 53), (ME, sport), 3, &m).unwrap();
                    b.truncate(n);
                    back.push((ethertype::IPV4, b));
                    continue;
                }
                assert_eq!(p.dst, FAR);
                let t = tcp::parse(&p).unwrap();
                if t.flags & flag::SYN != 0 {
                    self.syns += 1;
                    self.dialed = t.dport;
                    FROM.with(|f| f.set(t.dport));
                    self.port = t.sport;
                    self.next = t.seq.wrapping_add(1);
                    (self.sent, self.acked_syn) = (0, true);
                    self.asked.clear();
                    back.push((
                        ethertype::IPV4,
                        seg(self.port, (SISS, self.next, flag::SYN | flag::ACK), &[]),
                    ));
                    continue;
                }
                if !t.data.is_empty() && t.seq == self.next {
                    self.asked.extend_from_slice(t.data);
                    self.next = self.next.wrapping_add(t.data.len() as u32);
                    let at = (SISS + 1 + self.sent as u32, self.next, flag::ACK);
                    back.push((ethertype::IPV4, seg(self.port, at, &[])));
                }
            }
            // the request whole: the reply, a segment at a time
            let may = self.may();
            if self.acked_syn && self.sent < may {
                let k = (may - self.sent).min(1000);
                let mut flags = flag::ACK | flag::PSH;
                let done = self.sent + k == self.reply.len();
                if done && self.fin {
                    flags |= flag::FIN;
                }
                let data = self.reply[self.sent..self.sent + k].to_vec();
                back.push((
                    ethertype::IPV4,
                    seg(
                        self.port,
                        (SISS + 1 + self.sent as u32, self.next, flags),
                        &data,
                    ),
                ));
                self.sent += k;
            }
            for (et, b) in back {
                st.input(et, &b, now);
            }
        }
    }

    /// LegacySync's one connection: the asks go up it in order, the sound
    /// comes out whole with a page and the state split from it, an answer
    /// to an older ask is let go, and a new connection is told again what
    /// is wanted. Plain and through the tunnel alike.
    fn the_hub<T: Tunnel>(st: &mut Station<8192, T>, tunnel: bool) {
        use crate::hub::Hub;
        use rp_hublink::{Do, Kind, PIECE, head};
        let seal = |b: &[u8]| if tunnel { xor(b) } else { b.to_vec() };
        let piece = |k: Kind, ask: u8, last: bool, d: &[u8]| {
            let mut v = head(k, ask, last, d.len()).to_vec();
            v.extend_from_slice(d);
            seal(&v)
        };
        let proof: &[u8] = if tunnel { PROOF } else { b"" };
        let hello = [proof, &seal(b"HTTP/1.1 200 OK\r\n\r\n")].concat();
        let mut net = Net::new(&hello);
        net.tunnel = tunnel;
        st.link(MAC, Some(lease()));
        st.open(if tunnel {
            b"https://hub.example.org:80/link?k=secret"
        } else {
            b"http://hub.example.org/link?k=secret"
        })
        .unwrap();
        let mut h = Hub::new();
        h.sound(true);
        assert!(h.ask(&Do::Page("l=albums")));
        assert!(h.ask(&Do::Page("l=songs"))); // (in place of the first)
        assert!(h.ask(&Do::Pause) && h.ask(&Do::Next));
        assert!(h.waiting());
        let (mut heard, mut body, mut buf) = (Vec::new(), [0u8; 3000], [0u8; 700]);
        let mut t = 0;
        let mut go = |net: &mut Net, st: &mut _, h: &mut Hub, heard: &mut Vec<u8>, body: &mut _| {
            for _ in 0..60 {
                net.round(st, t);
                t += 10;
                let n = h.read(st, &mut buf, body);
                heard.extend_from_slice(&buf[..n]);
            }
        };
        go(&mut net, st, &mut h, &mut heard, &mut body);
        let asked = |net: &Net| {
            let a = &net.asked[if tunnel { HELLO.len() } else { 0 }..];
            String::from_utf8(seal(a)).unwrap()
        };
        assert!(
            asked(&net).ends_with("\r\n\r\n5 sound 1\n3 pause\n4 next\n2 page l=songs\n"),
            "{}",
            asked(&net)
        );
        let page: Vec<u8> = (0..1500u32).map(|i| (i % 251) as u8).collect();
        let sound: Vec<u8> = (0..4000u32).map(|i| (i * 7 % 241) as u8).collect();
        for p in [
            piece(Kind::State, 0, true, b"1\t1"),
            piece(Kind::Page, 1, true, b"an older ask's"),
            piece(Kind::Sound, 0, true, &sound[..900]),
            piece(Kind::Page, 2, false, &page[..PIECE]),
            piece(Kind::Sound, 0, true, &sound[900..1900]),
            piece(Kind::Page, 2, true, &page[PIECE..]),
            piece(Kind::Sound, 0, true, &sound[1900..2900]),
            piece(Kind::Sound, 0, true, &sound[2900..3900]),
            piece(Kind::Sound, 0, true, &sound[3900..]),
        ] {
            net.reply.extend_from_slice(&p);
        }
        go(&mut net, st, &mut h, &mut heard, &mut body);
        assert!(heard == sound, "{} of {}", heard.len(), sound.len());
        assert_eq!(h.state(), Some("1\t1"));
        assert_eq!(h.state(), None);
        assert_eq!(h.answer(), Some(Ok(1500)));
        // (it stays until the next ask: a cover is taken in parts)
        assert!(body[..1500] == page[..] && !h.waiting() && h.answer().is_some());
        // a refusal, and an answer longer than the room for it
        assert!(h.ask(&Do::Cover("https://i.scdn.co/a")) && h.answer().is_none());
        net.reply.extend(piece(Kind::No, 6, true, b"no cover"));
        go(&mut net, st, &mut h, &mut heard, &mut body);
        assert_eq!(h.answer(), Some(Err(8)));
        assert_eq!(&body[..8], b"no cover");
        assert!(h.ask(&Do::Page("l=recent")));
        for i in 0..4 {
            net.reply
                .extend(piece(Kind::Page, 7, i == 3, &page[..1000]));
        }
        go(&mut net, st, &mut h, &mut heard, &mut body);
        assert_eq!(h.answer(), Some(Err(0)));
        // bytes that aren't ours: a new connection, told again
        assert!(h.ask(&Do::Page("l=songs&from=50")));
        let links = st.connections();
        net.reply.extend(seal(b"garbage!"));
        go(&mut net, st, &mut h, &mut heard, &mut body);
        assert!(st.connections() > links, "{:?}", st.now());
        net.reply.truncate(hello.len());
        go(&mut net, st, &mut h, &mut heard, &mut body);
        go(&mut net, st, &mut h, &mut heard, &mut body);
        let a = asked(&net);
        assert!(a.contains(" sound 1\n8 page l=songs&from=50\n"), "{a}");
        assert!(h.waiting());
    }

    #[test]
    fn the_hubs_one_connection_carries_it_all() {
        use crate::hub::{is_hub, numbered};
        assert!(is_hub(b"https://pc.example.ts.net:8443/link?k=a") && is_hub(b"http://h/link"));
        for no in [
            &b"http://h/links"[..],
            b"http://link",
            b"/link",
            b"http://h/a/link",
        ] {
            assert!(!is_hub(no));
        }
        let mut b = [0u8; 20];
        assert_eq!(numbered("seek 900", &mut b), Some("1 seek 900"));
        assert_eq!(numbered("page l=songs&from=5000", &mut b), None);
        the_hub(&mut Station::<8192>::new(), false);
        the_hub(&mut Station::<8192, Toy>::with(Toy::default()), true);
    }

    fn icy_body(every: usize, sound: &[u8], title: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for (k, c) in sound.chunks(every).enumerate() {
            out.extend_from_slice(c);
            if c.len() == every {
                if k == 0 {
                    let mut m = b"StreamTitle='".to_vec();
                    m.extend_from_slice(title);
                    m.extend_from_slice(b"';");
                    m.resize(m.len().div_ceil(16) * 16, 0);
                    out.push((m.len() / 16) as u8);
                    out.extend_from_slice(&m);
                } else {
                    out.push(0);
                }
            }
        }
        out
    }

    /// R943 (2026-12-21): an ask with nothing at all heard 8 s after it
    /// was told is a dead connection: made again, and the ask told on the
    /// new one.
    #[test]
    fn an_ask_unanswered_8_s_makes_the_connection_again_and_asks_again() {
        use crate::hub::Source;
        let url = b"http://hub.example.org/link?k=secret";
        let mut net = Net::new(b"HTTP/1.1 200 OK\r\n\r\n");
        let mut s = Source::with(Station::<8192>::new());
        s.station.link(MAC, Some(lease()));
        let mut body = [0u8; 100];
        let mut t = 0;
        let mut go = |net: &mut Net, s: &mut Source<8192, Plain>, body: &mut [u8], step: u64| {
            for _ in 0..60 {
                t += step;
                net.round(&mut s.station, t);
                let mut d = || [t as u8; 32];
                s.step(t, Some(&mut d), body);
                s.read(&mut [0; 700], body);
            }
        };
        s.app_open(url).unwrap();
        assert!(s.ask("page l=songs"));
        go(&mut net, &mut s, &mut body, 10);
        let said = |n: &Net| String::from_utf8(n.asked.clone()).unwrap();
        assert_eq!(said(&net).matches("page l=songs").count(), 1);
        assert_eq!((s.stalls(), s.station.connections()), (0, 1));
        // 7 s of nothing: still waited for
        go(&mut net, &mut s, &mut body, 100);
        assert_eq!(s.stalls(), 0, "a slow answer is not a dead link");
        // past 8 s of nothing: the connection made again, the ask told again
        go(&mut net, &mut s, &mut body, 100);
        assert_eq!(s.stalls(), 1);
        // (asked again after the stream's own wait between tries)
        go(&mut net, &mut s, &mut body, 50);
        assert_eq!(s.station.connections(), 2, "made again");
        // (the test network's record is the new connection's)
        assert!(said(&net).ends_with("1 page l=songs\n"), "{}", said(&net));
    }

    /// LegacySync's connection kept for Music's library beside the player:
    /// opened in silence its answers still come, playing from it asks for
    /// the sound over the same connection, a pause and a stop end the sound
    /// alone, and it closes once neither wants it. A station in its place
    /// ends it; one that plays isn't taken from the player.
    #[test]
    fn the_library_is_read_in_silence_over_the_connection_that_plays() {
        use crate::hub::Source;
        use rp_hublink::{Kind, head};
        let url = b"http://hub.example.org/link?k=secret";
        let mut net = Net::new(b"HTTP/1.1 200 OK\r\n\r\n");
        let mut s = Source::with(Station::<8192>::new());
        s.station.link(MAC, Some(lease()));
        let mut body = [0u8; 100];
        let mut t = 0;
        let mut go = |net: &mut Net, s: &mut Source<8192, Plain>, body: &mut [u8]| {
            let mut heard = 0;
            for _ in 0..60 {
                t += 10;
                net.round(&mut s.station, t);
                s.step(t, None, body);
                heard += s.read(&mut [0; 700], body);
            }
            heard
        };
        assert_eq!(
            s.app_open(b"http://radio.example.org/live"),
            Err(Why::BadUrl)
        );
        assert!(!s.ask("page l=songs"), "not connected");
        s.app_open(url).unwrap();
        // open in silence: Wi-Fi may doze (today-0162)
        assert!(s.station.active() && !s.playing());
        assert!(s.ask("page l=songs") && !s.ask("sound 1") && !s.ask("dance"));
        assert_eq!(go(&mut net, &mut s, &mut body), 0);
        let said = |n: &Net| String::from_utf8(n.asked.clone()).unwrap();
        assert!(
            said(&net).ends_with("2 sound 0\n1 page l=songs\n"),
            "{}",
            said(&net)
        );
        net.reply.extend(head(Kind::Page, 1, true, 3));
        net.reply.extend(b"T\t0");
        go(&mut net, &mut s, &mut body);
        assert_eq!((s.answer(), &body[..3]), (Some(Ok(3)), &b"T\t0"[..]));
        // played from: the same connection, and its sound
        s.open(url).unwrap();
        assert!(s.playing());
        net.reply.extend(head(Kind::Sound, 0, true, 500));
        net.reply.extend([7; 500]);
        assert_eq!(go(&mut net, &mut s, &mut body), 500);
        assert!(said(&net).ends_with("3 sound 1\n"), "{}", said(&net));
        s.hold(true);
        go(&mut net, &mut s, &mut body);
        s.hold(false);
        go(&mut net, &mut s, &mut body);
        s.close();
        go(&mut net, &mut s, &mut body);
        assert!(
            said(&net).ends_with("5 sound 0\n4 pause\n7 sound 1\n6 resume\n9 sound 0\n8 pause\n"),
            "{}",
            said(&net)
        );
        assert_eq!(
            (s.station.connections(), s.station.now()),
            (1, Now::Playing)
        );
        s.app_close();
        assert_eq!(s.station.now(), Now::Idle);
        // left open with nothing asked, it closes by itself; asked, it stays
        s.app_open(url).unwrap();
        s.step(t + 100_000, None, &mut body);
        assert!(s.ask("page l=songs"));
        s.step(t + 219_000, None, &mut body);
        assert!(s.station.active());
        s.step(t + 220_000, None, &mut body);
        assert!(!s.station.active() && !s.ask("page l=songs"));
        // R1051: opened anew with the X51v up longer than that, a pass
        // before its first ask doesn't end it (its clock began at 0 again,
        // and Spotify over a station was "Your PC can't be reached")
        s.app_open(url).unwrap();
        s.step(t + 220_010, None, &mut body);
        assert!(s.ask("page l=songs"), "closed the moment it opened");
        s.app_close();
        // a station plays: the library waits for its end
        s.open(b"http://radio.example.org/live").unwrap();
        assert_eq!(s.app_open(url), Err(Why::BadUrl));
        s.app_close();
        assert!(s.station.active());
        s.close();
        assert!(!s.station.active());
    }

    /// The player's keys while LegacySync plays go to the PC's player, its
    /// song's place moves on between the PC's lines, and the player done with
    /// it, the PC is told to pause before the connection closes.
    #[test]
    fn the_players_keys_reach_the_pcs_player_and_a_stop_pauses_it() {
        use crate::hub::{Key, Source};
        use rp_hublink::{Kind, head};
        let mut net = Net::new(b"HTTP/1.1 200 OK\r\n\r\n");
        let mut s = Source::with(Station::<8192>::new());
        s.station.link(MAC, Some(lease()));
        let mut t = 0;
        let mut go = |net: &mut Net, s: &mut Source<8192, Plain>| {
            for _ in 0..60 {
                t += 10;
                net.round(&mut s.station, t);
                s.step(t, None, &mut [0; 100]);
                s.read(&mut [0; 700], &mut [0; 100]);
            }
        };
        assert!(!s.key(Key::Next), "nothing plays");
        s.open(b"http://hub.example.org/link?k=secret").unwrap();
        go(&mut net, &mut s);
        assert!(
            s.song().is_none() && !s.key(Key::Seek(500)),
            "no length yet"
        );
        let said = |n: &Net| String::from_utf8(n.asked.clone()).unwrap();
        let play = |net: &mut Net, on: u8, at: u32| {
            let l =
                std::format!("1\t{on}\t{at}\t200000\t0\t0\tspotify:track:1\tSong\tBand\tAlbum\t");
            net.reply.extend(head(Kind::State, 0, true, l.len()));
            net.reply.extend(l.as_bytes());
        };
        play(&mut net, 1, 10_000);
        go(&mut net, &mut s);
        let a = s.song().unwrap().at;
        go(&mut net, &mut s);
        let b = s.song().unwrap().at;
        assert!(a >= 10_000 && b == a + 600, "{a} {b}");
        assert!(s.key(Key::Next) && s.key(Key::Back) && s.key(Key::Seek(500)));
        assert!(s.key(Key::Shuffle(true)) && s.key(Key::Repeat(2)));
        go(&mut net, &mut s);
        assert!(
            said(&net).ends_with("next\n3 prev\n4 seek 100000\n5 shuffle 1\n6 repeat 2\n"),
            "{}",
            said(&net)
        );
        // paused there: its place stands still, and never runs past the end
        play(&mut net, 0, 50_000);
        go(&mut net, &mut s);
        let q = s.song().unwrap();
        assert!(!q.playing && q.at == 50_000 && q.by == "Band");
        play(&mut net, 1, 199_900);
        go(&mut net, &mut s);
        assert_eq!(s.song().unwrap().at, 200_000);
        s.close();
        assert!(
            s.song().is_none() && s.station.active(),
            "a word to say first"
        );
        go(&mut net, &mut s);
        assert!(said(&net).ends_with("7 pause\n"), "{}", said(&net));
        assert!(!s.station.active() && !s.key(Key::Next));
    }

    /// A station looked up, connected, asked, and heard: its sound whole
    /// with the metadata out, its name and song title kept; the request
    /// HTTP/1.0 and asking titles. It drops: asked again, sound again.
    #[test]
    fn a_station_plays_end_to_end_and_comes_back_when_it_drops() {
        let sound: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut reply =
            b"ICY 200 OK\r\nicy-name: Groove Radio\r\nicy-metaint: 1000\r\n\r\n".to_vec();
        reply.extend_from_slice(&icy_body(1000, &sound, b"Artist - Song"));
        let mut net = Net::new(&reply);
        net.fin = true;
        let mut st = Station::<8192>::new();
        st.link(MAC, Some(lease()));
        st.open(b"http://radio.example.org/live").unwrap();
        assert_eq!(st.now(), Now::Connecting);
        let mut got = Vec::new();
        let mut buf = [0u8; 700];
        let mut t = 0;
        while got.len() < sound.len() && t < 400 {
            net.round(&mut st, t * 10);
            let n = st.read(&mut buf);
            got.extend_from_slice(&buf[..n]);
            t += 1;
        }
        assert!(
            net.asked
                .starts_with(b"GET /live HTTP/1.0\r\nHost: radio.example.org\r\n")
        );
        assert_eq!(got, sound, "the sound whole, the metadata out");
        assert_eq!(st.names(), (&b"Groove Radio"[..], &b"Artist - Song"[..]));
        // the station closed after its reply: asked again, and heard again
        let mut again = false;
        for k in 0..100 {
            net.round(&mut st, t * 10 + k * 10);
            if st.read(&mut buf) > 0 && net.sent > 0 {
                again = true;
                break;
            }
        }
        assert!(again, "the dropped station asked again");
        assert_ne!(st.now(), Now::Failed(Why::Lost));
    }

    /// R1012 (run today-0239): a station that went quiet, came back
    /// through its gateway and was answered while it starts again is
    /// asked again after a wait, not stopped; a station that keeps
    /// refusing stops in the end, with the gateway's answer.
    #[test]
    fn a_gateway_s_refusal_while_the_station_starts_again_is_waited_out() {
        let sound: Vec<u8> = (0..3000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut good = b"HTTP/1.1 200 OK\r\nicy-name: Plaza\r\n\r\n".to_vec();
        good.extend_from_slice(&sound);
        let bad = b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n";
        let mut net = Net::new(&good);
        net.fin = true;
        let mut st = Station::<8192>::new();
        st.link(MAC, Some(lease()));
        st.open(b"http://radio.example.org/mp3").unwrap();
        let (mut buf, mut t) = ([0u8; 700], 0u64);
        let mut heard = 0;
        while heard < sound.len() && t < 4_000 {
            net.round(&mut st, t);
            heard += st.read(&mut buf);
            t += 10;
        }
        assert_eq!(heard, sound.len());
        // the station drops; its gateway refuses twice, then it is back
        net.reply = bad.to_vec();
        let mut refused = 0;
        let mut was = net.syns;
        let mut back = 0;
        for _ in 0..4_000 {
            net.round(&mut st, t);
            t += 10;
            if net.syns != was && net.sent > 0 {
                was = net.syns;
                refused += 1;
                if refused == 2 {
                    net.reply = good.clone();
                }
            }
            back += st.read(&mut buf);
            assert!(
                !matches!(st.now(), Now::Failed(_)),
                "stopped at {refused}: {:?} t {t}",
                st.now()
            );
            if back > 0 {
                break;
            }
        }
        assert!(refused >= 2 && back > 0, "refused {refused}, heard {back}");
        // one that never comes back: stopped, the gateway's word kept
        net.reply = bad.to_vec();
        net.fin = true;
        let mut end = None;
        for _ in 0..10_000 {
            net.round(&mut st, t);
            t += 10;
            st.read(&mut buf);
            if let Now::Failed(w) = st.now() {
                end = Some((w, t));
                break;
            }
        }
        let (w, at) = end.expect("stopped in the end");
        assert_eq!(w, Why::Refused(502));
        assert!(at > 30_000, "waited it out first: {at} ms");
    }

    /// The name not found, the station's refusal, a redirect to https,
    /// and no Wi-Fi each said as themselves.
    #[test]
    fn a_station_s_failures_are_said() {
        let run = |reply: &[u8], found: bool| {
            let mut net = Net::new(reply);
            net.name_found = found;
            let mut st = Station::<8192>::new();
            st.link(MAC, Some(lease()));
            st.open(b"radio.example.org").unwrap();
            for t in 0..200 {
                net.round(&mut st, t * 10);
                if let Now::Failed(_) = st.now() {
                    break;
                }
            }
            st.now()
        };
        assert_eq!(run(b"", false), Now::Failed(Why::Lookup));
        assert_eq!(
            run(b"HTTP/1.0 404 Not Found\r\n\r\n", true),
            Now::Failed(Why::Refused(404))
        );
        assert_eq!(
            run(
                b"HTTP/1.1 302 Found\r\nLocation: https://radio.example.org/\r\n\r\n",
                true
            ),
            Now::Failed(Why::Secure)
        );
        // no address ever: Wi-Fi isn't connected once the wait runs out
        let mut st = Station::<8192>::new();
        st.open(b"radio.example.org").unwrap();
        st.step(0, None);
        st.step(LINK_MS + 1, None);
        assert_eq!(st.now(), Now::Failed(Why::NoWifi));
        assert_eq!(st.open(b"https://x.org/"), Err(Why::Secure));
    }

    /// A proxy's pieces: what is never sent to one, the hosts taken, the
    /// `CONNECT` and the request in the form a proxy takes.
    #[test]
    fn a_proxy_is_asked_in_its_own_form_and_never_for_hosts_near_by() {
        for near in [
            "10.0.0.7",
            "192.168.1.20",
            "172.20.1.1",
            "127.0.0.1",
            "169.254.3.4",
            "100.101.102.103",
            "my-pc",
            "MY-PC.LOCAL",
            "box.tail1234.ts.net",
        ] {
            assert!(never_proxied(near), "{near}");
        }
        for far in [
            "radio.example.org",
            "93.184.216.34",
            "172.32.0.1",
            "100.128.0.1",
        ] {
            assert!(!never_proxied(far), "{far}");
        }
        assert!(Proxy::new(b"proxy.example.org", 3128).is_some());
        assert_eq!(
            Proxy::new(b"proxy.example.org", 3128).unwrap().host(),
            "proxy.example.org"
        );
        for bad in [&b""[..], b"-x.org", b"x.org.", b"a b", b"x/y"] {
            assert_eq!(Proxy::new(bad, 3128), None);
        }
        assert_eq!(Proxy::new(b"x.org", 0), None);
        assert_eq!(Proxy::new(&[b'a'; PROXY_MAX + 1], 80), None);
        let mut out = [0u8; 160];
        let n = connect_request("hub.example.org", 443, &mut out);
        assert_eq!(
            &out[..n],
            b"CONNECT hub.example.org:443 HTTP/1.0\r\nHost: hub.example.org:443\r\nUser-Agent: RetroPane\r\n\r\n"
        );
        assert_eq!(connect_request("hub.example.org", 443, &mut [0u8; 20]), 0);
        let u = Url::parse("http://radio.example.org:8000/live?x=1").unwrap();
        let n = u.request_via(&mut out, true);
        assert!(out[..n].starts_with(
            b"GET http://radio.example.org:8000/live?x=1 HTTP/1.0\r\nHost: radio.example.org\r\n"
        ));
        let u = Url::parse("http://radio.example.org/live").unwrap();
        let n = u.request_via(&mut out, true);
        assert!(out[..n].starts_with(b"GET http://radio.example.org/live HTTP/1.0\r\n"));
    }

    /// Through the network's proxy: a plain station asked of the proxy
    /// with the URL whole; an `https://` one through `CONNECT`, the request
    /// only inside the tunnel after the server's proof; the proxy's
    /// refusal (407: it wants a sign-in) said as that.
    #[test]
    fn a_station_goes_through_the_network_s_proxy() {
        let proxy = Proxy::new(b"proxy.example.org", 3128);
        let sound: Vec<u8> = (0..3000u32).map(|i| (i * 5 % 251) as u8).collect();
        let reply = [&b"ICY 200 OK\r\n\r\n"[..], &sound].concat();
        let mut net = Net::new(&reply);
        let mut st = Station::<8192>::new();
        st.set_proxy(proxy);
        st.link(MAC, Some(lease()));
        st.open(b"http://radio.example.org/live").unwrap();
        let (mut got, mut buf) = (Vec::new(), [0u8; 700]);
        for t in 0..300 {
            net.round(&mut st, t * 10);
            let n = st.read(&mut buf);
            got.extend_from_slice(&buf[..n]);
        }
        assert_eq!(net.dialed, 3128, "the proxy's port");
        assert!(
            net.asked.starts_with(
                b"GET http://radio.example.org/live HTTP/1.0\r\nHost: radio.example.org\r\n"
            ),
            "{:?}",
            String::from_utf8_lossy(&net.asked)
        );
        assert!(got == sound, "{} of {} bytes", got.len(), sound.len());

        let opened = b"HTTP/1.0 200 Connection established\r\n\r\n";
        let body = [&b"HTTP/1.0 200 OK\r\n\r\n"[..], &sound].concat();
        let run = |answer: &[u8]| {
            let mut net = Net::new(&[answer, PROOF, &xor(&body)].concat());
            (net.tunnel, net.connect_reply) = (true, answer.len());
            let mut st = Station::<8192, Toy>::with(Toy::default());
            st.set_proxy(proxy);
            st.link(MAC, Some(lease()));
            st.open(b"https://hub.example.org/spotify?k=secret")
                .unwrap();
            let (mut got, mut buf) = (Vec::new(), [0u8; 700]);
            for t in 0..400 {
                net.round(&mut st, t * 10);
                let n = st.read(&mut buf);
                got.extend_from_slice(&buf[..n]);
                if matches!(st.now(), Now::Failed(_)) {
                    break;
                }
            }
            (got, st, net)
        };
        let (got, st, net) = run(opened);
        assert_eq!(net.dialed, 3128);
        let c = net.asked.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert_eq!(
            &net.asked[..c],
            b"CONNECT hub.example.org:443 HTTP/1.0\r\nHost: hub.example.org:443\r\nUser-Agent: RetroPane\r\n\r\n"
        );
        assert_eq!(
            &net.asked[c..c + HELLO.len()],
            HELLO,
            "TLS only after the 200"
        );
        assert!(
            xor(&net.asked[c + HELLO.len()..]).starts_with(b"GET /spotify?k=secret HTTP/1.0\r\n"),
            "the request in origin form, inside the tunnel"
        );
        assert!(
            !net.asked.windows(6).any(|w| w == b"secret"),
            "in the clear"
        );
        assert!(
            got == sound,
            "{} of {} bytes, {:?}",
            got.len(),
            sound.len(),
            st.now()
        );
        let (got, st, net) = run(b"HTTP/1.0 407 Proxy Authentication Required\r\n\r\n");
        assert_eq!((got.len(), st.now()), (0, Now::Failed(Why::Refused(407))));
        assert!(!net.asked.windows(5).any(|w| w == HELLO), "no TLS begun");
    }

    /// Hosts near by never go to the proxy: the home PC by its own name is
    /// dialed itself.
    #[test]
    fn hosts_near_by_are_dialed_themselves_with_a_proxy_set() {
        let reply = b"HTTP/1.0 200 OK\r\n\r\nabc".to_vec();
        let mut net = Net::new(&reply);
        let mut st = Station::<8192>::new();
        st.set_proxy(Proxy::new(b"proxy.example.org", 3128));
        st.link(MAC, Some(lease()));
        st.open(b"http://my-pc:8000/x").unwrap();
        for t in 0..10 {
            net.round(&mut st, t * 10);
        }
        assert_eq!(net.dialed, 8000);
        assert!(net.asked.starts_with(b"GET /x HTTP/1.0\r\n"));
    }
}
