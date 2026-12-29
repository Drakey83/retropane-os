//! Wireless: the X51v's Wi-Fi and Bluetooth in one program
//! (docs/design/wireless.md, 2026-12-08).
//!
//! Windows Mobile spread this over three places (Connections, Network
//! Cards, Dell's WLAN Utility) and a Bluetooth applet, each a list of
//! names. Ours is one program, opened from Settings' two applets and the
//! status bar's Wi-Fi mark, and each row says what matters before a tap:
//! a network's signal and security and whether this X51v can join it
//! (802.11b only, WEP refused, with why); a device's kind, its state and
//! its battery where it reports one.
//!
//! Two layouts for the pick ([`Layout`]): A, both radios on one page; B, a
//! page each behind two chips. Every row is the D-pad's and the stylus's
//! alike, and the page scrolls 1:1 on the shared list.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

use rp_app::did;
use rp_app::kit::{self, DIM, FOCUS, Focus, Hits, tint};
use rp_app::radio;
use rp_app::scroll::{Answer, List};
use rp_app::{Argb, Cmd, Ctx, Event, Frame, Key, MARGIN, Program, Rect, Reply, W, WIDE};

/// The list's window: under the large title (and the chips in B).
/// How far from the card's right edge a tap still reaches a radio's
/// switch: the switch (76 wide) and a thumb's width round it.
const SWITCH_REACH: u16 = 128;
const VIEW_A: Rect = Rect::new(0, 112, W, 600 - 112);
const VIEW_B: Rect = Rect::new(0, 160, W, 600 - 160);
/// The chips' place in layout B.
const CHIPS: Rect = Rect::new(MARGIN, 116, WIDE, 36);
/// The room at a network row's right for its signal.
const BARS_W: u16 = 40;

/// The pick of layouts (wireless.md "The app").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// A: Wi-Fi, then Bluetooth, on one page.
    OnePage,
    /// B: a page each, behind two chips.
    Tabs,
}

/// A radio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Radio {
    /// Wi-Fi (the ACX100).
    WiFi,
    /// Bluetooth (the BRF6150).
    Bluetooth,
}

/// A network's security, as its beacon says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Security {
    /// None: anyone near can read what is sent.
    Open,
    /// WEP: broken since 2001, never joined.
    Wep,
    /// WPA (TKIP, 2003): broken, never joined.
    Wpa,
    /// WPA2-Personal.
    Wpa2,
    /// WPA3-Personal.
    Wpa3,
    /// Another RSN network: an account sign-in (802.1X) or ciphers this
    /// X51v lacks.
    Other,
}

/// Whether this X51v can join a network, and if not why.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    /// It can.
    Joins,
    /// The network doesn't let 802.11b devices join (its basic rates).
    No11b,
    /// WEP: refused (not safe).
    WepRefused,
    /// WPA with TKIP: refused (not safe).
    WpaRefused,
    /// Its security is one this X51v doesn't have (an account sign-in,
    /// other ciphers).
    NoSuite,
}

impl Fit {
    /// Judged as the driver judges (`rp_drv_acx100::frame::Bss`): its
    /// required rates against 802.11b's (`b_joins`), then its security
    /// (WPA2 where its RSN element offers CCMP with a password,
    /// `psk_ccmp`; WPA3 where it offers SAE with PMF, joined on the X51v
    /// since 2026-12-09, R643/R644; else [`Security::Other`]).
    #[must_use]
    pub const fn judge(security: Security, b_joins: bool) -> Self {
        if !b_joins {
            return Self::No11b;
        }
        match security {
            Security::Open | Security::Wpa2 | Security::Wpa3 => Self::Joins,
            Security::Wep => Self::WepRefused,
            Security::Wpa => Self::WpaRefused,
            Security::Other => Self::NoSuite,
        }
    }
}

/// A network seen.
#[derive(Clone, Copy, Debug)]
pub struct Net {
    /// Its name (SSID), at most 32 bytes.
    pub name: [u8; 32],
    /// The name's length.
    pub len: u8,
    /// Signal, 0 to 4 bars.
    pub bars: u8,
    /// Security.
    pub security: Security,
    /// Whether this X51v can join it.
    pub fit: Fit,
    /// Saved (joined before).
    pub saved: bool,
    /// Joined now.
    pub joined: bool,
    /// When it was joined, minutes since midnight.
    pub since: Option<u16>,
}

/// Signal bars from the received strength in dBm: 4 at -55 or better, 3
/// to -67, 2 to -75, 1 to -85, else 0 (802.11b's sensitivity is about
/// -85 dBm at 11 Mbit/s and -94 at 1: no bars still joins, slowly).
#[must_use]
pub const fn bars_of(dbm: i16) -> u8 {
    match dbm {
        -55.. => 4,
        -67..=-56 => 3,
        -75..=-68 => 2,
        -85..=-76 => 1,
        _ => 0,
    }
}

/// A Bluetooth device's kind (ADR-0033's allowed profiles).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A keyboard (HID).
    Keyboard,
    /// A mouse (HID).
    Mouse,
    /// A game controller (HID).
    Controller,
    /// Headphones or a headset (A2DP, HFP/HSP, AVRCP).
    Headset,
    /// Something this X51v has no profile for.
    Other,
}

impl Kind {
    /// From the Class of Device an inquiry reports (Bluetooth's assigned
    /// numbers: the major class in bits 12-8, the minor in 7-2).
    /// Peripherals: a keyboard (with or without a pointer) or a pointing
    /// device; audio: the kinds A2DP or the headset profiles serve
    /// (headset, hands-free, loudspeaker, headphones, portable or car
    /// audio, hi-fi). Anything else has no profile here.
    #[must_use]
    pub const fn from_class(class: u32) -> Self {
        let major = (class >> 8) & 0x1F;
        let minor = (class >> 2) & 0x3F;
        match major {
            5 => match minor >> 4 {
                1 | 3 => Self::Keyboard,
                2 => Self::Mouse,
                _ => Self::Other,
            },
            4 => match minor {
                1 | 2 | 5 | 6 | 7 | 8 | 10 => Self::Headset,
                _ => Self::Other,
            },
            _ => Self::Other,
        }
    }
}

/// A Bluetooth device, paired or found.
#[derive(Clone, Copy, Debug)]
pub struct Dev {
    /// Its name, at most 32 bytes.
    pub name: [u8; 32],
    /// The name's length.
    pub len: u8,
    /// Its kind.
    pub kind: Kind,
    /// Paired.
    pub paired: bool,
    /// Connected now.
    pub connected: bool,
    /// Battery percent, where it reports one.
    pub battery: Option<u8>,
    /// The radio service's number for it ([`rp_app::radio::Note::Found`]);
    /// [`NO_ID`] for a device the service never named (the samples).
    pub id: u8,
    /// Its services turned off ([`radio::BUTTONS_OFF`]).
    pub off: u8,
}

/// A device the radio service hasn't named.
pub const NO_ID: u8 = 0xFF;

/// The key on a device's own rows under it (CONNECT, DISCONNECT, TEST,
/// FORGET): one width, room for DISCONNECT's word.
const SUB_KEY: u16 = 132;

/// The room a paired row's arrow takes.
const ARROW: u16 = 28;

/// Whether the paired `d` has a CONNECT or DISCONNECT: a headset either, a
/// connected keyboard, mouse or controller only the second (R804: kit
/// os-0038's controller could not be let go of).
fn linkable(d: &Dev) -> bool {
    d.id != NO_ID && (d.kind == Kind::Headset || d.connected)
}

/// A field's place grown to its row's height, for the large letters typed.
fn tall(field: Rect) -> Rect {
    Rect::new(field.x, field.y - 5, field.w, field.h + 10)
}

/// One of a device's own rows under it: its words indented as the others,
/// its key at the right (the photo: these rows each looked different, one
/// key's word past its edge).
fn sub_key(f: &mut Frame, cx: &Ctx, r: Rect, note: &[u8], key: &[u8]) {
    kit::row_words(
        f,
        cx,
        Rect::new(r.x, r.y, r.w - SUB_KEY - 16, r.h),
        12,
        note,
        b"",
        b"",
        DIM,
    );
    kit::gel(
        f,
        cx,
        Rect::new(r.x + r.w - SUB_KEY - 12, r.y + 9, SUB_KEY, 34),
        key,
        false,
    );
}

/// What a tap or the D-pad's centre can hit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    /// A radio's switch.
    Switch(Radio),
    /// Layout B's chip.
    Chip(Radio),
    /// The dock's relay row.
    Dock,
    /// A network.
    Net(u8),
    /// The key on an open network's details (LEAVE for the joined one).
    NetKey(u8),
    /// A device.
    Dev(u8),
    /// A connected headset's TEST: the chime in it.
    DevTest(u8),
    /// A paired headset's buttons switch: whether they run the music.
    DevButtons(u8),
    /// An open paired device's CONNECT or DISCONNECT (a headset's).
    DevLink(u8),
    /// An open paired device's FORGET (asked once more, then done).
    DevForget(u8),
    /// The forget asked: KEEP, no.
    DevKeep(u8),
    /// An open paired device's RENAME (its name typed in its row), then
    /// SAVE.
    DevRename(u8),
    /// Find new devices.
    Pair,
    /// A key on the pairing page.
    PairKey(PairKey),
    /// A key on the incoming file's part (R677).
    File(FileKey),
    /// The connection card's DISCONNECT (joined) or CONNECT (left).
    Link,
    /// The connection card's CHECK.
    Check,
    /// The password page's field (the keyboard to it).
    JoinField,
    /// The password page's SHOW or HIDE.
    JoinShow,
    /// The password page's JOIN.
    JoinGo,
    /// The list's last row: a network added by hand (a hidden one).
    AddNet,
    /// The added network's name field.
    AddName,
    /// The added network's hidden switch.
    AddHidden,
    /// The connection card's DETAILS (or HIDE).
    Details,
    /// The details' RENEW.
    Renew,
    /// The details' PING: the ping page.
    PingOpen,
    /// The ping page's field.
    PingField,
    /// The ping page's PING.
    PingGo,
    /// An open network's IP SETTINGS: its address page.
    AddrOpen(u8),
    /// The address page's switch: by DHCP or set by hand.
    AddrMode,
    /// One of the address page's fields (see [`ADDR_FIELDS`]).
    AddrField(u8),
    /// The address page's SAVE.
    AddrSave,
    /// Wi-Fi's power save row: the next setting.
    Doze,
}

/// The address page's fields, in order (Windows Mobile's IP Address and
/// Name Servers tabs and its Connections' proxy, on one page).
const ADDR_FIELDS: [(&[u8], &[u8]); 7] = [
    (b"IP address", b"192.168.1.50"),
    (b"Subnet mask", b"255.255.255.0"),
    (b"Gateway", b"192.168.1.1"),
    (b"Name server", b"Blank: the router's"),
    (b"Alternate name server", b"Blank: the router's"),
    (b"Web proxy", b"Blank: none"),
    (b"Proxy port", b"8080"),
];
/// The proxy's fields.
const PROXY_FIELD: usize = 5;
const PORT_FIELD: usize = 6;
/// The last field.
const LAST_FIELD: u8 = 6;

/// A network's address page (Windows Mobile's Network Adapters, kept per
/// network as Android does): by DHCP or set by hand, and name servers.
#[derive(Clone, Copy)]
struct Addressing {
    name: [u8; 32],
    len: u8,
    by_hand: bool,
    text: [[u8; 15]; 5],
    lens: [u8; 5],
    /// The web proxy's host and port as typed.
    proxy: [u8; radio::PROXY_HOST],
    plen: u8,
    port: [u8; 5],
    port_len: u8,
    /// The field typed into.
    at: u8,
    /// Fields that aren't right, a bit each; `BAD_SUBNET`: the gateway
    /// isn't on the address's subnet.
    bad: u8,
    saved: bool,
}

/// The gateway is off the address's subnet.
const BAD_SUBNET: u8 = 0x80;

impl Addressing {
    fn field(&self, k: usize) -> &[u8] {
        match k {
            PROXY_FIELD => &self.proxy[..usize::from(self.plen)],
            PORT_FIELD => &self.port[..usize::from(self.port_len)],
            _ => &self.text[k][..usize::from(self.lens[k])],
        }
    }

    /// A character typed into field `k`, if it may go there: digits and
    /// dots in an address, a host's letters, digits, dots and dashes in the
    /// proxy, digits in its port.
    fn push(&mut self, k: usize, c: char) -> bool {
        let (buf, len): (&mut [u8], &mut u8) = match k {
            PROXY_FIELD if c.is_ascii_alphanumeric() || c == '.' || c == '-' => {
                (&mut self.proxy, &mut self.plen)
            }
            PORT_FIELD if c.is_ascii_digit() => (&mut self.port, &mut self.port_len),
            0..=4 if c.is_ascii_digit() || c == '.' => (&mut self.text[k], &mut self.lens[k]),
            _ => return false,
        };
        let Some(slot) = buf.get_mut(usize::from(*len)) else {
            return false;
        };
        *slot = c.to_ascii_lowercase() as u8;
        *len += 1;
        true
    }

    /// The last character of field `k` taken away.
    fn pop(&mut self, k: usize) {
        let len = match k {
            PROXY_FIELD => &mut self.plen,
            PORT_FIELD => &mut self.port_len,
            _ => &mut self.lens[k.min(4)],
        };
        *len = len.saturating_sub(1);
    }

    fn fill(&mut self, a: radio::WifiAddress) {
        let p = a.proxy.host();
        self.proxy[..p.len()].copy_from_slice(p);
        self.plen = p.len() as u8;
        let mut d = [0u8; 8];
        let pd: &[u8] = if p.is_empty() {
            b""
        } else {
            dec16(a.proxy.port, &mut d)
        };
        let pn = pd.len().min(5);
        self.port[..pn].copy_from_slice(&pd[..pn]);
        self.port_len = pn as u8;
        self.by_hand = a.by_hand;
        for (k, ip) in [a.addr, a.mask, a.router, a.dns[0], a.dns[1]]
            .into_iter()
            .enumerate()
        {
            let mut d = [0u8; 16];
            let m = if ip == [0; 4] {
                0
            } else {
                dotted(ip, &mut d).min(15)
            };
            self.text[k][..m].copy_from_slice(&d[..m]);
            self.lens[k] = m as u8;
        }
    }

    /// The fields read: the settings, or the bad fields' bits. Blank is
    /// none, except the address and mask set by hand.
    fn read(&self) -> Result<radio::WifiAddress, u8> {
        let mut ip = [[0u8; 4]; 5];
        let mut bad = 0u8;
        for (k, slot) in ip.iter_mut().enumerate() {
            let t = self.field(k);
            let needed = self.by_hand && k < 2;
            let used = self.by_hand || k >= 3;
            if !used || (t.is_empty() && !needed) {
                continue;
            }
            match parse_ip(t) {
                Some(v) if v != [0; 4] => *slot = v,
                _ => bad |= 1 << k,
            }
        }
        if self.by_hand && bad & 3 == 0 {
            let [a, m, g] = [ip[0], ip[1], ip[2]].map(u32::from_be_bytes);
            // a mask is ones then zeros; the address neither the subnet's
            // first nor its broadcast
            let mask_ok = m != 0 && m.leading_ones() + m.trailing_zeros() == 32;
            if !mask_ok {
                bad |= 2;
            } else if a & !m == 0 || a | m == u32::MAX {
                bad |= 1;
            } else if ip[2] != [0; 4] && (g & m != a & m || g == a) {
                bad |= BAD_SUBNET | 4;
            }
        }
        // the proxy: a host as a URL's and a port, or none (blank)
        let mut proxy = radio::WifiProxy::default();
        let host = self.field(PROXY_FIELD);
        if !host.is_empty() {
            let host_ok = !host.starts_with(b".")
                && !host.starts_with(b"-")
                && !host.ends_with(b".")
                && !host.ends_with(b"-");
            let port = core::str::from_utf8(self.field(PORT_FIELD))
                .ok()
                .and_then(|p| p.parse::<u16>().ok())
                .filter(|&p| p > 0);
            if !host_ok {
                bad |= 1 << PROXY_FIELD;
            }
            match port {
                Some(p) => proxy.port = p,
                None => bad |= 1 << PORT_FIELD,
            }
            proxy.host[..host.len()].copy_from_slice(host);
            proxy.len = host.len() as u8;
        }
        if bad != 0 {
            return Err(bad);
        }
        Ok(radio::WifiAddress {
            by_hand: self.by_hand,
            addr: ip[0],
            mask: ip[1],
            router: ip[2],
            dns: [ip[3], ip[4]],
            proxy,
        })
    }
}

/// The details card's rows, PING and RENEW the last two.
const DETAIL_ROWS: u16 = 13;

/// The ping page (Dell's Ping): an address typed, four echoes.
#[derive(Clone, Copy)]
struct Pinging {
    addr: [u8; 15],
    alen: u8,
    /// The answers, once asked.
    replies: Option<[radio::Echo; 4]>,
    done: bool,
    /// The address typed isn't one.
    bad: bool,
    /// The keyboard up for the address: from the page's opening until
    /// DONE or PING sends it, again when the field is tapped (kit
    /// os-0018, 2026-12-11: DONE sent the ping and left the keyboard up
    /// with no way to close it, over the echoes).
    typing: bool,
}

/// A dotted IPv4 address read: four numbers 0-255, nothing else.
fn parse_ip(s: &[u8]) -> Option<[u8; 4]> {
    let mut ip = [0u8; 4];
    let mut parts = s.split(|&c| c == b'.');
    for slot in &mut ip {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 3 || !p.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let v = p.iter().fold(0u16, |a, &d| a * 10 + u16::from(d - b'0'));
        *slot = u8::try_from(v).ok()?;
    }
    parts.next().is_none().then_some(ip)
}

/// A network being joined from its JOIN: its password typed on the X51v
/// (Windows Mobile's network key, typed once and kept).
#[derive(Clone, Copy)]
struct Joining {
    net: Net,
    pass: [u8; radio::PASS],
    plen: u8,
    /// The password shown, not dots.
    show: bool,
    /// Added by hand: the name typed too (Windows Mobile's Add New).
    typed: bool,
    /// Added by hand and hidden: its name asked for by the OS's probes.
    hidden: bool,
    /// The field typed into: the name (added by hand) or the password.
    on_name: bool,
}

impl Joining {
    /// A network's password page.
    fn of(net: Net) -> Self {
        Self {
            net,
            pass: [0; radio::PASS],
            plen: 0,
            show: false,
            typed: false,
            hidden: false,
            on_name: false,
        }
    }

    /// A network added by hand: its name first.
    fn by_hand() -> Self {
        Self {
            typed: true,
            on_name: true,
            ..Self::of(Net::new(b"", 0, Security::Wpa2, Fit::Joins))
        }
    }

    /// Whether JOIN can go: 8 to 63 characters (WPA's rule); one added by
    /// hand may be open (no password), its security found when it answers.
    fn ready(&self) -> bool {
        let pass = (8..=radio::PASS).contains(&usize::from(self.plen));
        if self.typed {
            self.net.len > 0 && (pass || self.plen == 0)
        } else {
            pass
        }
    }

    /// The password's bytes wiped.
    fn wipe(&mut self) {
        self.pass = [0; radio::PASS];
        self.plen = 0;
        core::hint::black_box(&self.pass);
    }
}

/// The connection check as the app shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Check {
    /// Not asked since the join.
    Idle,
    /// Asked; the answers not back.
    Running,
    /// The answers.
    Done([radio::Hop; 3]),
}

/// `ip` as dotted decimal in `out`: its length.
fn dotted(ip: [u8; 4], out: &mut [u8; 16]) -> usize {
    let mut m = 0;
    for (j, v) in ip.iter().enumerate() {
        if j > 0 {
            out[m] = b'.';
            m += 1;
        }
        let mut t = [0u8; 4];
        let digits = dec(*v, &mut t);
        out[m..m + digits.len()].copy_from_slice(digits);
        m += digits.len();
    }
    m
}

/// `ip` dotted into `out`: its length.
fn dotted_in(ip: [u8; 4], out: &mut [u8; 64]) -> usize {
    let mut d = [0u8; 16];
    let m = dotted(ip, &mut d);
    join(out, &[&d[..m]])
}

/// `ip` dotted, or "None" for zeros.
fn ip_or_none(ip: [u8; 4], out: &mut [u8; 64]) -> usize {
    if ip == [0; 4] {
        join(out, &[b"None"])
    } else {
        dotted_in(ip, out)
    }
}

/// A link address as six hex pairs.
fn mac_in(m: [u8; 6], out: &mut [u8; 64]) -> usize {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut n = 0;
    for (k, b) in m.iter().enumerate() {
        if k > 0 {
            out[n] = b':';
            n += 1;
        }
        out[n] = HEX[usize::from(b >> 4)];
        out[n + 1] = HEX[usize::from(b & 15)];
        n += 2;
    }
    n
}

/// The signal in a word (Dell's Best, Good, Normal, Poor; the bars'
/// edges): -55 dBm or better excellent, to -67 good, to -75 fair, to -85
/// weak, else very weak.
fn signal_word(dbm: i8) -> &'static [u8] {
    match dbm {
        -55..=0 => b"excellent",
        -67..=-56 => b"good",
        -75..=-68 => b"fair",
        -85..=-76 => b"weak",
        _ => b"very weak",
    }
}

/// `s` seconds as "2 h 5 min" (minutes under an hour, "1 min" at least).
fn span(s: u32, out: &mut [u8]) -> usize {
    let (h, m) = (s / 3600, (s % 3600) / 60);
    let mut t = [0u8; 16];
    let mut u = [0u8; 16];
    match (h, m) {
        (0, m) => join(out, &[dec32(m.max(1), &mut t), b" min"]),
        (h, 0) => join(out, &[dec32(h, &mut t), b" h"]),
        (h, m) => join(out, &[dec32(h, &mut t), b" h ", dec32(m, &mut u), b" min"]),
    }
}

/// `v` in decimal with commas every three digits.
fn dec32(v: u32, out: &mut [u8; 16]) -> &[u8] {
    let mut t = [0u8; 16];
    let mut k = t.len();
    let mut v = v;
    let mut digits = 0;
    loop {
        if digits > 0 && digits % 3 == 0 {
            k -= 1;
            t[k] = b',';
        }
        k -= 1;
        t[k] = b'0' + (v % 10) as u8;
        v /= 10;
        digits += 1;
        if v == 0 {
            break;
        }
    }
    let n = t.len() - k;
    out[..n].copy_from_slice(&t[k..]);
    &out[..n]
}

/// The check's answers in words: each hop's time, or where it stopped
/// ("Router 3 ms, name 24 ms, internet 19 ms"; "Router 3 ms, no name
/// server answer").
fn check_words(h: [radio::Hop; 3], out: &mut [u8; 80]) -> usize {
    use radio::Hop;
    if h[0] == Hop::Skipped {
        return join(out, &[b"Not connected"]);
    }
    let names: [&[u8]; 3] = [b"Router ", b"name ", b"internet "];
    let fails: [&[u8]; 3] = [
        b"No answer from the router",
        b"no answer from the name server",
        b"no answer from the internet",
    ];
    let mut n = 0;
    for (i, hop) in h.iter().enumerate() {
        if i > 0 && *hop != Hop::Skipped {
            n += join(&mut out[n..], &[b", "]);
        }
        match hop {
            Hop::Ms(ms) => {
                let mut t = [0u8; 8];
                let d = dec16(*ms, &mut t);
                n += join(&mut out[n..], &[names[i], d, b" ms"]);
            }
            Hop::NoAnswer => n += join(&mut out[n..], &[fails[i]]),
            Hop::Skipped => {}
        }
    }
    n
}

/// Networks and devices kept at most.
pub const NETS: usize = 12;
/// Devices kept at most.
pub const DEVS: usize = 8;

/// The program.
pub struct Wireless {
    layout: Layout,
    tab: Radio,
    wifi: bool,
    bt: bool,
    /// A switch pressed and the radio not there yet (kit os-0019): Wi-Fi's
    /// and Bluetooth's wanted state until the radio service says it is so.
    wifi_going: Option<bool>,
    bt_going: Option<bool>,
    /// The dock's relay is carrying the internet now.
    dock: bool,
    /// Wi-Fi's power save as the OS keeps it (Dell's Power tab).
    doze: radio::Doze,
    nets: [Option<Net>; NETS],
    devs: [Option<Dev>; DEVS],
    /// The network whose details are open under its row.
    open: Option<u8>,
    /// The paired device whose keys are open under its row.
    dev_open: Option<u8>,
    /// The open device whose FORGET was tapped: asked once more (R757).
    forget_ask: Option<u8>,
    /// The paired device being renamed (its place) and the name typed so
    /// far (Windows Mobile's Display Name), kept as the OS shows it once
    /// saved.
    renaming: Option<(u8, [u8; 32], u8)>,
    /// The device the OS was asked to forget.
    forgetting: Option<u8>,
    /// The last pairing that failed on its row, and why (R757).
    failed: Option<(u8, pair::Why)>,
    /// The privacy word shown under a pairing once already.
    notice_shown: bool,
    list: List,
    /// Where the list opens, applied at the first draw (its height known).
    start: Option<i32>,
    top: i32,
    hits: Hits<Hit, 32>,
    nav: Hits<Hit, 32>,
    focus: Focus,
    /// The device being paired (its place) and the pairing's flow.
    pairing: Option<(u8, pair::Flow)>,
    /// The row just paired, awaiting its bond's number from the OS.
    numbered: Option<u8>,
    /// Random bytes for a keyboard's next PIN.
    fresh: Option<[u8; 32]>,
    /// The owner's own PIN sent (PAIR pressed).
    sent: bool,
    /// What to ask the radios next (taken by the shell), oldest first.
    asks: [Option<radio::Ask>; 4],
    /// The pairing's stage and PIN the radio was last asked to pair with:
    /// asked once each.
    paged: Option<(pair::Stage, [u8; radio::PIN], u8)>,
    /// A search under way.
    searching: bool,
    /// The last search's end: how many devices not yet paired it left listed
    /// (kit os-0019).
    found_last: Option<u8>,
    /// The paired headset asked connected, until the OS says how it went.
    connecting: Option<u8>,
    /// A headset just paired, by its row: connected as soon as its bond's
    /// number comes (R725: one tap pairs and connects, as Android and iOS
    /// do; kit os-0020 asked a second tap behind the row's keys).
    connect_after: Option<u8>,
    /// This visit to the Bluetooth page searched by itself already (R725:
    /// the page looks as it opens, as the modern ones do, once a visit).
    auto_searched: bool,
    /// TEST asked of a headset not yet connected: the chime once it is.
    test_owed: Option<u8>,
    /// A Wi-Fi scan under way (the OS listening channel by channel).
    scanning: bool,
    /// The joined network's address.
    addr: Option<[u8; 4]>,
    /// The saved network left by DISCONNECT (its name): CONNECT joins it
    /// again.
    left: Option<Net>,
    /// The connection check.
    check: Check,
    /// JOIN's password page, open.
    joining: Option<Joining>,
    /// A network asked joined (JOIN), until it joins or is refused.
    trying: Option<Net>,
    /// Why the last join didn't happen, until the next join.
    refused: Option<radio::WifiWhy>,
    /// The joined network's details, as the OS last told them.
    info: Option<radio::WifiInfo>,
    /// The details card open.
    details: bool,
    /// The ping page, open.
    pinging: Option<Pinging>,
    /// The address page, open.
    addressing: Option<Addressing>,
    /// The clock's minute at the last note (a join's "since").
    minute: u16,
    /// The hero's way (R681) and its gauge's picture.
    hero: Hero,
    /// The connected Bluetooth link's signal, percent (the radio
    /// service's reads; `None` until one comes, or with nothing connected).
    signal: Option<u8>,
    gauge: hero::Gauge,
    /// A file a paired phone or PC offers (R677), and how it is asked.
    offer: Option<offer::Offer>,
    offer_look: OfferLook,
}

fn name32(s: &[u8]) -> ([u8; 32], u8) {
    let mut n = [0u8; 32];
    let k = s.len().min(32);
    n[..k].copy_from_slice(&s[..k]);
    (n, k as u8)
}

impl Net {
    /// A network.
    #[must_use]
    pub fn new(name: &[u8], bars: u8, security: Security, fit: Fit) -> Self {
        let (name, len) = name32(name);
        Self {
            name,
            len,
            bars: bars.min(4),
            security,
            fit,
            saved: false,
            joined: false,
            since: None,
        }
    }

    fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.len)]
    }
}

impl Dev {
    /// A device.
    #[must_use]
    pub fn new(
        name: &[u8],
        kind: Kind,
        paired: bool,
        connected: bool,
        battery: Option<u8>,
    ) -> Self {
        let (name, len) = name32(name);
        Self {
            name,
            len,
            kind,
            paired,
            connected,
            battery,
            id: NO_ID,
            off: 0,
        }
    }

    /// Its name as the radio gave it (empty: none yet).
    #[must_use]
    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.len)]
    }
}

/// `text` then `more` into `out`: the bytes written. A device's kind,
/// as its row says it: what the class says is sound is "Audio"
/// (headphones, a headset, a speaker or a car's), never "headphones"
/// for a speaker (the photo: the Pixoo-Max).
fn kind_word(k: Kind) -> &'static [u8] {
    match k {
        Kind::Keyboard => b"Keyboard",
        Kind::Mouse => b"Mouse",
        Kind::Controller => b"Controller",
        Kind::Headset => b"Audio",
        Kind::Other => b"Device",
    }
}

/// A device's row title: its name, else its kind (a search's first
/// answers come before their names), "Unnamed device" for one of no kind.
fn dev_title(d: &Dev) -> &[u8] {
    match (d.name().is_empty(), d.kind) {
        (false, _) => d.name(),
        (true, Kind::Other) => b"Unnamed device",
        (true, k) => kind_word(k),
    }
}

fn join(out: &mut [u8], parts: &[&[u8]]) -> usize {
    let mut n = 0;
    for p in parts {
        let k = p.len().min(out.len() - n);
        out[n..n + k].copy_from_slice(&p[..k]);
        n += k;
    }
    n
}

/// Devices the community has paired with an X51v (R680), by a part of the
/// name they give: a found one says so before the user pairs it. The
/// names are the products' (the community's thread); what each sends over
/// the air is checked when one is found (R680).
const KNOWN: [&[u8]; 2] = [b"HB030B", b"KeyFolio Pro"];

/// A found device's name holds one of [`KNOWN`] (letters' case ignored).
fn known(name: &[u8]) -> bool {
    KNOWN
        .iter()
        .any(|k| name.windows(k.len()).any(|w| w.eq_ignore_ascii_case(k)))
}

/// A byte as decimal digits.
fn dec(v: u8, out: &mut [u8; 4]) -> &[u8] {
    let mut n = 0;
    if v >= 100 {
        out[n] = b'0' + v / 100;
        n += 1;
    }
    if v >= 10 {
        out[n] = b'0' + (v / 10) % 10;
        n += 1;
    }
    out[n] = b'0' + v % 10;
    &out[..=n]
}

/// `v` in decimal in `out`.
fn dec16(v: u16, out: &mut [u8; 8]) -> &[u8] {
    let mut t = [0u8; 5];
    let mut k = 5;
    let mut v = v;
    loop {
        k -= 1;
        t[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    let n = 5 - k;
    out[..n].copy_from_slice(&t[k..]);
    &out[..n]
}

/// A percent as digits.
fn percent(v: u8, out: &mut [u8; 4]) -> &[u8] {
    let v = v.min(100);
    let mut n = 0;
    if v >= 100 {
        out[n] = b'1';
        n += 1;
    }
    if v >= 10 {
        out[n] = b'0' + (v / 10) % 10;
        n += 1;
    }
    out[n] = b'0' + v % 10;
    out[n + 1] = b'%';
    &out[..n + 2]
}

impl Wireless {
    /// Wireless with nothing seen yet, both radios as `wifi` and `bt`.
    #[must_use]
    pub fn new(layout: Layout, wifi: bool, bt: bool) -> Self {
        Self {
            layout,
            tab: Radio::WiFi,
            wifi,
            bt,
            wifi_going: None,
            bt_going: None,
            dock: false,
            doze: radio::Doze::Auto,
            nets: [None; NETS],
            devs: [None; DEVS],
            open: None,
            dev_open: None,
            forget_ask: None,
            renaming: None,
            forgetting: None,
            failed: None,
            notice_shown: false,
            list: List::new(),
            start: None,
            top: 0,
            hits: Hits::new(),
            nav: Hits::new(),
            focus: Focus::default(),
            pairing: None,
            numbered: None,
            offer: None,
            offer_look: OfferLook::Card,
            fresh: None,
            sent: false,
            asks: [None; 4],
            paged: None,
            searching: false,
            found_last: None,
            connecting: None,
            connect_after: None,
            auto_searched: false,
            test_owed: None,
            scanning: false,
            addr: None,
            left: None,
            check: Check::Idle,
            joining: None,
            trying: None,
            refused: None,
            info: None,
            details: false,
            pinging: None,
            addressing: None,
            minute: 0,
            hero: Hero::Gauge,
            signal: None,
            gauge: None,
        }
    }

    /// The sample networks and devices the mock-ups show (and the tests
    /// read): one joined, one saved, open, one that refuses 802.11b, one
    /// WEP; a connected keyboard with its battery, a paired headset, a
    /// mouse found, a device with no profile here.
    #[must_use]
    pub fn sample(layout: Layout) -> Self {
        let mut w = Self::new(layout, true, true);
        let mut home = Net::new(b"Home", 4, Security::Wpa2, Fit::Joins);
        home.saved = true;
        home.joined = true;
        home.since = Some(9 * 60 + 12);
        let mut office = Net::new(b"Office", 2, Security::Wpa3, Fit::Joins);
        office.saved = true;
        let nets = [
            home,
            Net::new(b"Neighbors 2.4", 3, Security::Wpa2, Fit::Joins),
            office,
            Net::new(b"Cafe Wi-Fi", 2, Security::Open, Fit::Joins),
            Net::new(b"Fast-5G only", 3, Security::Wpa2, Fit::No11b),
            Net::new(b"Old router", 1, Security::Wep, Fit::WepRefused),
        ];
        for (i, n) in nets.into_iter().enumerate() {
            w.nets[i] = Some(n);
        }
        let devs = [
            Dev::new(b"Folding keyboard", Kind::Keyboard, true, true, Some(80)),
            Dev::new(b"Headphones", Kind::Headset, true, false, None),
            Dev::new(b"Travel mouse", Kind::Mouse, false, false, None),
            Dev::new(b"Car stereo", Kind::Other, false, false, None),
        ];
        for (i, d) in devs.into_iter().enumerate() {
            w.devs[i] = Some(d);
        }
        w.open = Some(1);
        w
    }

    /// The page opened scrolled down `px` (the mock-ups' look further
    /// down).
    pub fn start_at(&mut self, px: i32) {
        self.start = Some(px);
    }

    /// Where `h` was last drawn on the screen (the emulator's walk taps
    /// it, as Settings' `spot`).
    #[must_use]
    pub fn spot(&self, h: Hit) -> Option<Rect> {
        // (a row under the more-below key isn't shown: a tap there moves
        // the list on)
        self.hits
            .find(h)
            .filter(|r| self.nav.find(h).is_none() || !self.list.under(r.y + r.h / 2))
    }

    /// The device kept at place `i`, if any (the emulator's walk finds the
    /// one it pairs).
    #[must_use]
    pub fn dev(&self, i: u8) -> Option<&Dev> {
        self.devs.get(usize::from(i))?.as_ref()
    }

    /// The Bluetooth page shown first (layout B), for its mock-up.
    pub fn show_tab(&mut self, r: Radio) {
        if self.tab != r {
            self.auto_searched = false;
        }
        self.tab = r;
        self.list.top();
        self.bt_auto();
    }

    /// The Bluetooth page looks by itself once a visit (R725): its radio
    /// on, nothing connected (the BRF6150 can't inquire under a headset's
    /// sound without cutting it), no pairing or search under way.
    fn bt_auto(&mut self) {
        if self.tab == Radio::Bluetooth
            && self.bt
            && self.bt_going.is_none()
            && !self.auto_searched
            && !self.searching
            && self.pairing.is_none()
            && self.offer.is_none()
            && !self.devs.iter().flatten().any(|d| d.connected)
        {
            self.auto_searched = true;
            self.search();
        }
    }

    /// A scan begins: the networks neither saved nor joined are forgotten
    /// (what the scan hears again comes back; what moved away goes).
    pub fn scan_begins(&mut self) {
        for s in &mut self.nets {
            if s.is_some_and(|n| !n.saved && !n.joined) {
                *s = None;
            }
        }
        if self
            .open
            .is_some_and(|o| self.nets[usize::from(o)].is_none())
        {
            self.open = None;
        }
    }

    /// A network the scan heard (one access point's beacon): merged by
    /// name, the strongest access point's signal kept; a hidden network
    /// (no name) is passed over. With every place taken, it replaces the
    /// weakest network neither saved nor joined, if it is stronger.
    pub fn heard(&mut self, net: Net) {
        if net.len == 0 {
            return;
        }
        if let Some(n) = self
            .nets
            .iter_mut()
            .flatten()
            .find(|n| n.name() == net.name())
        {
            n.bars = n.bars.max(net.bars);
            // One of its access points refusing 802.11b doesn't stop the
            // others: the network fits if any does.
            if net.fit == Fit::Joins || n.fit == Fit::No11b {
                n.fit = net.fit;
                n.security = net.security;
            }
            return;
        }
        if let Some(s) = self.nets.iter_mut().find(|s| s.is_none()) {
            *s = Some(net);
            return;
        }
        let weakest = self
            .nets
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.filter(|n| !n.saved && !n.joined).map(|n| (n.bars, i)))
            .min();
        if let Some((b, i)) = weakest
            && b < net.bars
        {
            self.nets[i] = Some(net);
            if self.open == Some(i as u8) {
                self.open = None;
            }
        }
    }

    /// The network named `name` is joined now (`at`, minutes since
    /// midnight), or none is (`name` empty); joining saves it.
    pub fn joined(&mut self, name: &[u8], at: u16) {
        for n in self.nets.iter_mut().flatten() {
            let me = !name.is_empty() && n.name() == name;
            if me && !n.joined {
                n.since = Some(at);
            } else if !me {
                n.since = None;
            }
            n.joined = me;
            n.saved |= me;
        }
    }

    /// A device an inquiry found, or one paired: merged by name (its
    /// address is the radio service's), its kind from its class.
    pub fn found(&mut self, dev: Dev) {
        // A row is its device's by number first (R754: matched by name
        // alone, every unnamed device was one row, and a search's find of
        // a paired headset gave the paired row the search's number, so
        // CONNECT on it asked for a device the OS doesn't keep). A name
        // joins rows only when there is one: a found device becoming
        // paired, or a paired one seen again by a search, which leaves
        // the paired row's number as it is.
        let named = !dev.name().is_empty();
        let by_id = |d: &Dev| dev.id != NO_ID && d.id == dev.id && d.paired == dev.paired;
        let at = self
            .devs
            .iter()
            .position(|s| s.as_ref().is_some_and(by_id))
            .or_else(|| {
                self.devs.iter().position(|s| {
                    s.as_ref().is_some_and(|d| {
                        named && d.name() == dev.name() && (dev.paired || d.paired)
                    })
                })
            })
            .or_else(|| {
                // 2026-12-21 (kit 6b961e70): a bond's note, unnamed, after
                // the pairing page had closed, matched neither the paired
                // row (still under the search's number) nor its name, and
                // came as a second row. A bond's number (0x80 up) joins
                // the paired row of its kind still under a search's
                // number.
                self.devs.iter().position(|s| {
                    s.as_ref().is_some_and(|d| {
                        dev.paired
                            && dev.id != NO_ID
                            && dev.id >= 0x80
                            && d.paired
                            && d.id < 0x80
                            && d.kind == dev.kind
                    })
                })
            });
        if let Some(d) = at.and_then(|i| self.devs[i].as_mut()) {
            // a paired row keeps its own number when a search sees it
            if dev.id != NO_ID && (dev.paired || !d.paired) {
                d.id = dev.id;
            }
            d.kind = dev.kind;
            d.paired |= dev.paired;
            d.connected = dev.connected;
            d.battery = dev.battery.or(d.battery);
            // its name as it comes (a search reads names a second or two
            // after it finds the devices: os-0038 showed every device as
            // "Unnamed device" with "A50", "Pixoo-Max" and the rest named
            // in the OS's notes, the row never taking them)
            if named {
                (d.name, d.len) = (dev.name, dev.len);
            }
            self.signal_kept();
            return;
        }
        if let Some(s) = self.devs.iter_mut().find(|s| s.is_none()) {
            *s = Some(dev);
        } else if let Some(s) = self.devs.iter_mut().find(|s| s.is_some_and(|d| !d.paired)) {
            // Every place taken: a found device replaces one only found.
            *s = Some(dev);
        }
        self.signal_kept();
    }

    /// The link's signal dropped once nothing is connected (the next
    /// link's first read comes within a second).
    fn signal_kept(&mut self) {
        if !self.bt || !self.devs.iter().flatten().any(|d| d.connected) {
            self.signal = None;
        }
    }

    /// The radios switched on or off (the radio service's word).
    pub fn radios(&mut self, wifi: bool, bt: bool) {
        // While a switch is on its way, the old word doesn't flip it back.
        if self.wifi_going.is_none_or(|w| w == wifi) {
            self.wifi_going = None;
            self.wifi = wifi;
        }
        // on again: the battery no longer holds it
        if wifi && self.refused == Some(radio::WifiWhy::LowBattery) {
            self.refused = None;
        }
        if self.bt_going.is_none_or(|b| b == bt) {
            self.bt_going = None;
            if self.bt && !bt {
                self.search_rows_dropped();
                self.searching = false;
                self.auto_searched = false;
            }
            self.bt = bt;
        }
        self.bt_auto();
    }

    /// The networks kept now.
    pub fn nets(&self) -> impl Iterator<Item = &Net> {
        self.nets.iter().flatten()
    }

    /// The devices kept now.
    pub fn devs(&self) -> impl Iterator<Item = &Dev> {
        self.devs.iter().flatten()
    }

    /// The list's window.
    fn view(&self) -> Rect {
        match self.layout {
            Layout::OnePage => VIEW_A,
            Layout::Tabs => VIEW_B,
        }
    }

    /// The summary under the title.
    fn summary<'a>(&self, out: &'a mut [u8; 64]) -> &'a [u8] {
        let joined = self.nets.iter().flatten().find(|n| n.joined);
        let n = match (self.wifi, joined) {
            (false, _) => join(out, &[b"Wi-Fi off"]),
            (true, Some(j)) => join(out, &[b"On ", j.name()]),
            (true, None) if self.scanning => join(out, &[b"Wi-Fi on, looking for networks"]),
            (true, None) if self.dock => join(out, &[b"The dock's internet"]),
            (true, None) => join(out, &[b"Wi-Fi on, not joined"]),
        };
        let n = n + join(
            &mut out[n..],
            &[if self.bt {
                b", Bluetooth on" as &[u8]
            } else {
                b", Bluetooth off"
            }],
        );
        &out[..n]
    }

    /// A target `h` at `r` (its `y` ignored) drawn at screen row `y`.
    fn target(&mut self, h: Hit, r: Rect, y: i32) {
        if let Ok(cy) = u16::try_from(y - self.top) {
            self.nav.add(Rect::new(r.x, cy, r.w, r.h), h);
        }
        let view = self.view();
        let bottom = i32::from(view.y) + i32::from(view.h);
        if y + i32::from(r.h) > i32::from(view.y)
            && y < bottom
            && let Ok(sy) = u16::try_from(y.max(0))
        {
            self.hits
                .add(Rect::new(r.x, sy, r.w, r.h).intersect(&view), h);
        }
    }

    /// A section head at `y` in the list.
    fn head(&self, f: &mut Frame, cx: &Ctx, y: i32, s: &[u8]) {
        if let Ok(sy) = u16::try_from(y)
            && self.list.shows(self.view(), y, 22)
        {
            kit::section(f, cx, sy, s, DIM);
        }
    }

    /// A card of `rows` at `y` in the list, cut at the window's top.
    fn card(&self, f: &mut Frame, cx: &Ctx, y: i32, rows: u16) -> Option<kit::Group> {
        let h = i32::from(rows * kit::ROW + 8);
        if self.list.shows(self.view(), y, h) {
            kit::group_at(f, cx, MARGIN, y, WIDE, rows, 0)
        } else {
            None
        }
    }

    /// A radio's part: its switch row (and the dock's under Wi-Fi). The
    /// next row's top.
    fn radio_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32, r: Radio) -> i32 {
        let on = match r {
            Radio::WiFi => self.wifi,
            Radio::Bluetooth => self.bt,
        };
        let rows = if r == Radio::WiFi { 3 } else { 1 };
        let card = self.card(f, cx, y, rows);
        let mut s = [0u8; 64];
        let (title, note): (&[u8], &[u8]) = match r {
            Radio::WiFi => (
                b"Wi-Fi",
                if on {
                    let j = self.nets.iter().flatten().find(|n| n.joined);
                    match j {
                        Some(j) => {
                            let n = join(&mut s, &[b"Joined ", j.name(), b", 802.11b"]);
                            &s[..n]
                        }
                        None => b"Looking for your networks",
                    }
                } else if self.refused == Some(radio::WifiWhy::LowBattery) {
                    b"Off: the battery is low, dock it to turn it on"
                } else {
                    b"Off: the radio sleeps"
                },
            ),
            Radio::Bluetooth => (
                b"Bluetooth",
                if on {
                    // page scan only (ADR-0033 R6): nobody can find it
                    b"Hidden: only paired devices connect"
                } else {
                    b"Off: the radio sleeps"
                },
            ),
        };
        // On its way: what the radio is doing, said until it's done.
        let going = match r {
            Radio::WiFi => self.wifi_going,
            Radio::Bluetooth => self.bt_going,
        };
        let (note, key): (&[u8], &[u8]) = match going {
            Some(true) => (b"Turning on: starting the radio", b"..."),
            Some(false) => (b"Turning off", b"..."),
            None => (note, if on { b"ON" } else { b"OFF" }),
        };
        if let Some(row) = card.and_then(|c| c.row(0)) {
            let words = Rect::new(row.x, row.y, row.w - 92, row.h);
            kit::row_words(f, cx, words, 0, title, note, b"", DIM);
            let sw = Rect::new(row.x + row.w - 88, row.y + 9, 76, 34);
            kit::gel(f, cx, sw, key, on);
        }
        // The switch alone turns the radio on or off, with room round it
        // for a thumb (run today-0174, 2026-12-18: Wi-Fi off three times,
        // on again seconds later, each from a tap on the row; the whole
        // row was the switch, so a tap on its words to look turned the
        // radio off). The words are only words now, as on today's phones;
        // Windows Mobile's Wireless Manager made the whole button the
        // switch.
        self.target(
            Hit::Switch(r),
            Rect::new(MARGIN + WIDE - SWITCH_REACH, 0, SWITCH_REACH, kit::ROW),
            y + 4,
        );
        if r == Radio::WiFi {
            if let Some(row) = card.and_then(|c| c.row(1)) {
                let (note, value): (&[u8], &[u8]) = if self.dock {
                    (b"The internet through your PC now", b"IN USE")
                } else {
                    (b"The internet through your PC when docked", b"READY")
                };
                kit::row_words(f, cx, row, 0, b"The dock", note, value, DIM);
            }
            self.target(
                Hit::Dock,
                Rect::new(MARGIN, 0, WIDE, kit::ROW),
                y + 4 + i32::from(kit::ROW),
            );
            // Dell's Power tab (wireless.md "Power save"): a tap steps it
            if let Some(row) = card.and_then(|c| c.row(2)) {
                let (note, value): (&[u8], &[u8]) = match self.doze {
                    radio::Doze::Auto => (b"Dozes when idle, to save battery", b"AUTO"),
                    radio::Doze::On => (b"Always dozes: replies a beat later", b"ON"),
                    radio::Doze::Off => (b"Never dozes: the quickest replies", b"OFF"),
                };
                kit::row_words(f, cx, row, 0, b"Power save", note, value, DIM);
            }
            self.target(
                Hit::Doze,
                Rect::new(MARGIN, 0, WIDE, kit::ROW),
                y + 4 + 2 * i32::from(kit::ROW),
            );
        }
        y += i32::from(rows * kit::ROW + 8) + 10;
        y
    }

    /// JOIN: `net` with `pass`, kept sealed by the OS for next time.
    fn join_now(&mut self, net: Net, pass: &[u8]) {
        self.join_as(net, pass, false);
    }

    /// JOIN, a hidden network's name asked for by the OS's probes.
    fn join_as(&mut self, net: Net, pass: &[u8], hidden: bool) {
        let mut p = radio::Hidden([0u8; radio::PASS]);
        let n = pass.len().min(radio::PASS);
        p.0[..n].copy_from_slice(&pass[..n]);
        self.ask(radio::Ask::WifiSave {
            name: net.name,
            len: net.len,
            pass: p,
            plen: n as u8,
            hidden,
        });
        p.0 = [0; radio::PASS];
        core::hint::black_box(&p);
        self.trying = Some(net);
        self.refused = None;
        self.left = None;
        self.open = None;
        self.scanning = true;
    }

    /// The password page's JOIN (or the keyboard's DONE).
    fn join_typed(&mut self) {
        let Some(mut j) = self.joining else { return };
        if !j.ready() {
            return;
        }
        self.joining = None;
        self.join_as(j.net, &j.pass[..usize::from(j.plen)], j.hidden);
        j.wipe();
    }

    /// The password page closed, its password wiped.
    fn join_cancel(&mut self) {
        if let Some(mut j) = self.joining.take() {
            j.wipe();
        }
    }

    /// PING on the ping page (or the keyboard's DONE): the address read
    /// and asked of the OS.
    fn ping_go(&mut self) {
        let Some(p) = self.pinging.as_mut() else {
            return;
        };
        // sent: the keyboard goes, the echoes show whole
        p.typing = false;
        if p.replies.is_some() && !p.done {
            return;
        }
        match parse_ip(&p.addr[..usize::from(p.alen)]) {
            Some(ip) => {
                p.bad = false;
                p.replies = Some([radio::Echo::Waiting; 4]);
                p.done = false;
                self.ask(radio::Ask::WifiPing(ip));
            }
            None => p.bad = true,
        }
    }

    /// The ping page: the address, PING, then each echo's answer.
    fn ping_part(&mut self, f: &mut Frame, cx: &Ctx, y: i32) -> i32 {
        let Some(p) = self.pinging else { return y };
        let card = self.card(f, cx, y, 6);
        if let Some(r) = card.and_then(|c| c.row(0)) {
            let note: &[u8] = if p.bad {
                b"Type an address like 192.168.1.1"
            } else if self.joined_net().is_none() {
                b"Not connected: join a network first"
            } else {
                b"Four echoes, a second apart"
            };
            let w = Rect::new(r.x, r.y, r.w - 140, r.h);
            kit::row_words(f, cx, w, 0, b"Ping an address", note, b"", DIM);
            let running = p.replies.is_some() && !p.done;
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                if running { b"PINGING" } else { b"PING" },
                !running,
            );
        }
        self.target(Hit::PingGo, Rect::new(MARGIN, 0, WIDE, kit::ROW), y + 4);
        if let Some(r) = card.and_then(|c| c.row(1)) {
            let field = Rect::new(r.x + 12, r.y + 7, r.w - 24, r.h - 14);
            let a = &p.addr[..usize::from(p.alen)];
            if p.typing {
                kit::typed(f, cx, tall(field), a, b"192.168.1.1", true);
            } else {
                kit::pressed(f, cx, field);
                let (tx, room) = (field.x + 10, field.w - 20);
                kit::fitted(f, tx, field.y + 24, cx.fonts.ui, kit::TEXT, a, room);
            }
        }
        self.target(
            Hit::PingField,
            Rect::new(MARGIN, 0, WIDE, kit::ROW),
            y + 4 + i32::from(kit::ROW),
        );
        for k in 0..4u16 {
            let Some(r) = card.and_then(|c| c.row(2 + k)) else {
                continue;
            };
            let mut t = [0u8; 48];
            let mut d = [0u8; 8];
            let words: &[u8] = match p.replies.map(|e| e[usize::from(k)]) {
                None => b"",
                Some(radio::Echo::Waiting) => b"Waiting...",
                Some(radio::Echo::Ms(ms)) => {
                    let n = join(&mut t, &[b"Answered in ", dec16(ms, &mut d), b" ms"]);
                    &t[..n]
                }
                Some(radio::Echo::NoAnswer) => b"No answer in a second",
                Some(radio::Echo::NoRoute) => b"No route: nothing on the way answered",
            };
            let mut l = [0u8; 12];
            let ln = join(&mut l, &[b"Echo ", &[b'1' + k as u8]]);
            kit::row_words(f, cx, r, 0, &l[..ln], words, b"", DIM);
        }
        y + i32::from(6 * kit::ROW + 8) + 10
    }

    /// SAVE on the address page (or the keyboard's DONE on its last
    /// field): the fields checked, then asked of the OS.
    fn addr_save(&mut self) {
        let Some(a) = self.addressing.as_mut() else {
            return;
        };
        match a.read() {
            Ok(set) => {
                a.bad = 0;
                a.saved = true;
                let (name, len) = (a.name, a.len);
                self.ask(radio::Ask::WifiAddress { name, len, set });
            }
            Err(bad) => {
                a.bad = bad;
                a.saved = false;
                // the first bad field typed into next
                a.at = (bad & 0x7F).trailing_zeros().min(u32::from(LAST_FIELD)) as u8;
            }
        }
    }

    /// The address page: by DHCP or by hand, the five fields, SAVE.
    fn addr_part(&mut self, f: &mut Frame, cx: &Ctx, y: i32) -> i32 {
        let Some(a) = self.addressing else { return y };
        let rows = 2 + ADDR_FIELDS.len() as u16;
        let card = self.card(f, cx, y, rows);
        if let Some(r) = card.and_then(|c| c.row(0)) {
            let mut t = [0u8; 48];
            let n = join(
                &mut t,
                &[b"IP settings: ", &a.name[..usize::from(a.len).min(32)]],
            );
            let note: &[u8] = if a.bad & BAD_SUBNET != 0 {
                b"The gateway isn't on the address's subnet"
            } else if a.bad & (1 << PROXY_FIELD | 1 << PORT_FIELD) != 0 {
                b"Type a proxy like proxy.example.org and its port"
            } else if a.bad != 0 {
                b"Type an address like 192.168.1.50"
            } else if a.saved {
                b"Saved: taken at once if joined"
            } else {
                b"Kept for this network"
            };
            let w = Rect::new(r.x, r.y, r.w - 140, r.h);
            kit::row_words(f, cx, w, 0, &t[..n], note, b"", DIM);
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                b"SAVE",
                true,
            );
        }
        self.target(Hit::AddrSave, Rect::new(MARGIN, 0, WIDE, kit::ROW), y + 4);
        if let Some(r) = card.and_then(|c| c.row(1)) {
            let (what, key): (&[u8], &[u8]) = if a.by_hand {
                (b"Set by hand", b"AUTOMATIC")
            } else {
                (b"Automatic, from the router (DHCP)", b"BY HAND")
            };
            let w = Rect::new(r.x, r.y, r.w - 140, r.h);
            kit::row_words(f, cx, w, 0, b"Address", what, b"", DIM);
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                key,
                false,
            );
        }
        self.target(
            Hit::AddrMode,
            Rect::new(MARGIN, 0, WIDE, kit::ROW),
            y + 4 + i32::from(kit::ROW),
        );
        for (k, (label, hint)) in ADDR_FIELDS.iter().enumerate() {
            let row = 2 + k as u16;
            let used = a.by_hand || k >= 3;
            if let Some(r) = card.and_then(|c| c.row(row)) {
                let lw = 168;
                let color = if a.bad & (1 << k) != 0 { FOCUS } else { DIM };
                kit::row_words(
                    f,
                    cx,
                    Rect::new(r.x, r.y, lw, r.h),
                    0,
                    label,
                    b"",
                    b"",
                    color,
                );
                let field = Rect::new(r.x + lw, r.y + 7, r.w - lw - 12, r.h - 14);
                let t = a.field(k);
                let (tx, room) = (field.x + 10, field.w - 20);
                let typing = used && usize::from(a.at) == k;
                if used && !typing {
                    kit::pressed(f, cx, field);
                }
                if typing {
                    kit::typed(f, cx, tall(field), t, hint, true);
                } else if !used {
                    kit::text(
                        f,
                        tx,
                        field.y + 24,
                        cx.fonts.ui,
                        kit::alpha(DIM, 0x90),
                        b"From the router",
                    );
                } else if t.is_empty() {
                    kit::text(
                        f,
                        tx,
                        field.y + 24,
                        cx.fonts.ui,
                        kit::alpha(DIM, 0x90),
                        hint,
                    );
                } else {
                    kit::fitted(f, tx, field.y + 24, cx.fonts.ui, kit::TEXT, t, room);
                }
            }
            if used {
                self.target(
                    Hit::AddrField(k as u8),
                    Rect::new(MARGIN, 0, WIDE, kit::ROW),
                    y + 4 + i32::from(row * kit::ROW),
                );
            }
        }
        y + i32::from(rows * kit::ROW + 8) + 10
    }

    /// JOIN's password page: the network, the password (dots unless
    /// SHOW), SHOW and JOIN, each on its own row.
    fn join_part(&mut self, f: &mut Frame, cx: &Ctx, y: i32) -> i32 {
        let Some(j) = self.joining else { return y };
        // added by hand: the name and the hidden switch above the password
        let top = if j.typed { 2u16 } else { 0 };
        let card = self.card(f, cx, y, 3 + top);
        if j.typed {
            if let Some(r) = card.and_then(|c| c.row(0)) {
                let field = Rect::new(r.x + 12, r.y + 7, r.w - 24, r.h - 14);
                if !j.on_name {
                    kit::pressed(f, cx, field);
                }
                let (tx, room) = (field.x + 10, field.w - 20);
                if j.on_name {
                    kit::typed(f, cx, tall(field), j.net.name(), b"Network name", true);
                } else if j.net.len == 0 {
                    kit::text(
                        f,
                        tx,
                        field.y + 24,
                        cx.fonts.ui,
                        kit::alpha(DIM, 0x90),
                        b"Network name",
                    );
                } else {
                    kit::fitted(
                        f,
                        tx,
                        field.y + 24,
                        cx.fonts.ui,
                        kit::TEXT,
                        j.net.name(),
                        room,
                    );
                }
            }
            self.target(Hit::AddName, Rect::new(MARGIN, 0, WIDE, kit::ROW), y + 4);
            if let Some(r) = card.and_then(|c| c.row(1)) {
                let w = Rect::new(r.x, r.y, r.w - 140, r.h);
                let note: &[u8] = if j.hidden {
                    b"Asked for by name; only hidden ones are"
                } else {
                    b"Its name is broadcast"
                };
                kit::row_words(f, cx, w, 0, b"Hidden network", note, b"", DIM);
                kit::gel(
                    f,
                    cx,
                    Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                    if j.hidden { b"YES" } else { b"NO" },
                    j.hidden,
                );
            }
            self.target(
                Hit::AddHidden,
                Rect::new(MARGIN, 0, WIDE, kit::ROW),
                y + 4 + i32::from(kit::ROW),
            );
        } else {
            let sec: &[u8] = match j.net.security {
                Security::Wpa3 => b"WPA3: its password once; kept sealed on this X51v",
                _ => b"WPA2: its password once; kept sealed on this X51v",
            };
            if let Some(r) = card.and_then(|c| c.row(0)) {
                kit::row_words(f, cx, r, 0, j.net.name(), sec, b"", DIM);
            }
        }
        let (y0, y) = (y, y + i32::from(top) * i32::from(kit::ROW));
        if let Some(r) = card.and_then(|c| c.row(1 + top)) {
            let field = Rect::new(r.x + 12, r.y + 7, r.w - 24, r.h - 14);
            if j.on_name {
                kit::pressed(f, cx, field);
            }
            let n = usize::from(j.plen);
            let dots = [b'*'; radio::PASS];
            let shown: &[u8] = if j.show { &j.pass[..n] } else { &dots[..n] };
            let (tx, room) = (field.x + 10, field.w - 20);
            if !j.on_name {
                kit::typed(f, cx, tall(field), shown, b"Password", true);
            } else if n == 0 {
                kit::text(
                    f,
                    tx,
                    field.y + 24,
                    cx.fonts.ui,
                    kit::alpha(DIM, 0x90),
                    b"Password",
                );
            } else {
                kit::fitted(f, tx, field.y + 24, cx.fonts.ui, kit::TEXT, shown, room);
            }
        }
        self.target(
            Hit::JoinField,
            Rect::new(MARGIN, 0, WIDE, kit::ROW),
            y + 4 + i32::from(kit::ROW),
        );
        if let Some(r) = card.and_then(|c| c.row(2 + top)) {
            let mut c = [0u8; 48];
            let n = join(
                &mut c,
                &[match j.plen {
                    0 if j.typed => b"None for an open network" as &[u8],
                    0..=7 => b"At least 8 characters",
                    _ => b"DONE or JOIN joins it",
                }],
            );
            let w = Rect::new(r.x, r.y, r.w - 236, r.h);
            kit::row_words(
                f,
                cx,
                w,
                0,
                if j.show { b"Shown" } else { b"Hidden" },
                &c[..n],
                b"",
                DIM,
            );
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 232, r.y + 9, 96, 34),
                if j.show { b"HIDE" } else { b"SHOW" },
                false,
            );
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 128, r.y + 9, 116, 34),
                b"JOIN",
                j.ready(),
            );
        }
        let ky = y + 4 + 2 * i32::from(kit::ROW);
        self.target(
            Hit::JoinShow,
            Rect::new(MARGIN, 0, WIDE - 124, kit::ROW),
            ky,
        );
        self.target(
            Hit::JoinGo,
            Rect::new(MARGIN + WIDE - 124, 0, 124, kit::ROW),
            ky,
        );
        y0 + i32::from((3 + top) * kit::ROW + 8) + 10
    }

    /// The network joined, if any.
    fn joined_net(&self) -> Option<Net> {
        self.nets.iter().flatten().find(|n| n.joined).copied()
    }

    /// DISCONNECT: the network left, kept for CONNECT.
    fn disconnect(&mut self) {
        self.left = self.joined_net();
        self.ask(radio::Ask::WifiLeave);
    }

    /// The connection card (2026-12-11): the network joined and
    /// DISCONNECT, then CHECK and its three answers; after a DISCONNECT,
    /// CONNECT. Each key on its own row, the D-pad's Down reaching each.
    fn link_part(&mut self, f: &mut Frame, cx: &Ctx, y: i32) -> i32 {
        let joined = self.joined_net();
        let Some(net) = joined.or(self.trying).or(self.left).filter(|_| self.wifi) else {
            return y;
        };
        // a refusal said while trying; a clash said whoever started the
        // join (a saved network joins by itself, and isn't tried again)
        let trying = joined.is_none()
            && (self.trying.is_some() || self.refused == Some(radio::WifiWhy::Clash));
        let rows = if joined.is_some() { 3 } else { 1 };
        let card = self.card(f, cx, y, rows);
        let mut a = [0u8; 64];
        let note: &[u8] = match (joined, self.addr) {
            (Some(_), Some(ip)) => {
                let mut d = [0u8; 16];
                let m = dotted(ip, &mut d);
                let n = join(&mut a, &[b"Connected, address ", &d[..m]]);
                &a[..n]
            }
            (Some(_), None) => b"Connected",
            (None, _) if trying => match self.refused {
                Some(radio::WifiWhy::WrongPassword) => {
                    b"Not joined: the network said the password is wrong"
                }
                Some(radio::WifiWhy::Passphrase) => b"Not joined: a password is 8 to 63 characters",
                Some(radio::WifiWhy::Unsupported) => {
                    b"Not joined: its security isn't one this X51v speaks"
                }
                Some(radio::WifiWhy::NotKept) => b"Not joined: the card couldn't keep it",
                Some(radio::WifiWhy::NoKey) => b"Not joined: no key to seal it with yet",
                Some(radio::WifiWhy::Clash) => b"Not joined: another device has the address set",
                Some(radio::WifiWhy::LowBattery) => b"Not joined: the battery is low, dock it",
                None => b"Joining: listening for it, then the password",
            },
            (None, _) if self.scanning => b"Connecting...",
            (None, _) => b"Disconnected: CONNECT joins it again",
        };
        if let Some(r) = card.and_then(|c| c.row(0)) {
            let words = Rect::new(r.x, r.y, r.w - 140, r.h);
            kit::row_words(f, cx, words, 0, net.name(), note, b"", DIM);
            let key: &[u8] = match (joined.is_some(), trying, self.refused.is_some()) {
                (true, ..) => b"DISCONNECT",
                (false, true, true) => b"TRY AGAIN",
                (false, true, false) => b"CANCEL",
                _ => b"CONNECT",
            };
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                key,
                joined.is_none(),
            );
        }
        self.target(Hit::Link, Rect::new(MARGIN, 0, WIDE, kit::ROW), y + 4);
        if joined.is_some() {
            let mut t = [0u8; 80];
            let words: &[u8] = match self.check {
                Check::Idle => b"Router, a name lookup, the internet",
                Check::Running => b"Checking...",
                Check::Done(h) => {
                    let n = check_words(h, &mut t);
                    &t[..n]
                }
            };
            if let Some(r) = card.and_then(|c| c.row(1)) {
                let w = Rect::new(r.x, r.y, r.w - 140, r.h);
                kit::row_words(f, cx, w, 0, b"Connection check", words, b"", DIM);
                kit::gel(
                    f,
                    cx,
                    Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                    b"CHECK",
                    self.check != Check::Running,
                );
            }
            self.target(
                Hit::Check,
                Rect::new(MARGIN, 0, WIDE, kit::ROW),
                y + 4 + i32::from(kit::ROW),
            );
            if let Some(r) = card.and_then(|c| c.row(2)) {
                let w = Rect::new(r.x, r.y, r.w - 140, r.h);
                kit::row_words(
                    f,
                    cx,
                    w,
                    0,
                    b"Details",
                    b"Addresses, channel, signal, the lease",
                    b"",
                    DIM,
                );
                kit::gel(
                    f,
                    cx,
                    Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                    if self.details { b"HIDE" } else { b"DETAILS" },
                    false,
                );
            }
            self.target(
                Hit::Details,
                Rect::new(MARGIN, 0, WIDE, kit::ROW),
                y + 4 + 2 * i32::from(kit::ROW),
            );
        }
        let mut y = y + i32::from(rows * kit::ROW + 8) + 10;
        if joined.is_some() && self.details {
            y = self.details_part(f, cx, y);
        }
        y
    }

    /// The joined network's details (Dell's Network Info and Config):
    /// each a row, RENEW the last.
    fn details_part(&mut self, f: &mut Frame, cx: &Ctx, y: i32) -> i32 {
        let i = self.info.unwrap_or_default();
        let card = self.card(f, cx, y, DETAIL_ROWS);
        let mut v = [0u8; 64];
        for k in 0..DETAIL_ROWS - 2 {
            let (label, n): (&[u8], usize) = match k {
                0 => (b"Address", self.addr.map_or(0, |a| dotted_in(a, &mut v))),
                1 => (b"Subnet mask", dotted_in(i.mask, &mut v)),
                2 => (b"Router", ip_or_none(i.router, &mut v)),
                3 => (b"Name servers", {
                    let mut n = ip_or_none(i.dns[0], &mut v);
                    if i.dns[1] != [0; 4] {
                        n += join(&mut v[n..], &[b", "]);
                        let mut d = [0u8; 16];
                        let m = dotted(i.dns[1], &mut d);
                        n += join(&mut v[n..], &[&d[..m]]);
                    }
                    n
                }),
                4 => (b"This X51v's Wi-Fi address", mac_in(i.mac, &mut v)),
                5 => (b"Access point", mac_in(i.bssid, &mut v)),
                6 => (b"Channel and speed", {
                    let mut t = [0u8; 8];
                    let mut n = join(&mut v, &[b"Channel ", dec16(u16::from(i.channel), &mut t)]);
                    let mbps: &[u8] = match i.rate {
                        0 => b"",
                        2 => b", 1 Mbit/s",
                        4 => b", 2 Mbit/s",
                        11 => b", 5.5 Mbit/s",
                        _ => b", 11 Mbit/s",
                    };
                    n += join(&mut v[n..], &[mbps]);
                    n
                }),
                7 => (b"Signal when joined", {
                    if i.dbm == 0 {
                        join(&mut v, &[b"Not known"])
                    } else {
                        let mut t = [0u8; 8];
                        let d = dec16(i.dbm.unsigned_abs().into(), &mut t);
                        join(&mut v, &[b"-", d, b" dBm, ", signal_word(i.dbm)])
                    }
                }),
                8 => (b"Address lease", {
                    let mut n = span(i.lease, &mut v);
                    n += join(&mut v[n..], &[b", "]);
                    let m = span(i.left, &mut v[n..]);
                    n += m;
                    n += join(&mut v[n..], &[b" left"]);
                    n
                }),
                9 => (b"Traffic", {
                    let mut t = [0u8; 16];
                    let mut n = join(&mut v, &[dec32(i.sent, &mut t), b" sent, "]);
                    n += join(&mut v[n..], &[dec32(i.got, &mut t), b" received"]);
                    if i.dropped + i.refused > 0 {
                        n += join(
                            &mut v[n..],
                            &[b", ", dec32(i.dropped + i.refused, &mut t), b" lost"],
                        );
                    }
                    n
                }),
                // Dell's About: the driver's and the firmware's versions
                _ => (b"Wi-Fi chip", {
                    let fw = &i.firmware[..i.firmware.iter().position(|&b| b == 0).unwrap_or(16)];
                    let named: &[u8] = if fw.is_empty() { b"not named" } else { fw };
                    join(&mut v, &[b"TI ACX100, firmware ", named])
                }),
            };
            if let Some(r) = card.and_then(|c| c.row(k)) {
                kit::row_words(f, cx, r, 0, label, &v[..n], b"", DIM);
            }
        }
        if let Some(r) = card.and_then(|c| c.row(DETAIL_ROWS - 2)) {
            let w = Rect::new(r.x, r.y, r.w - 140, r.h);
            kit::row_words(
                f,
                cx,
                w,
                0,
                b"Ping an address",
                b"Four echoes, each one's time",
                b"",
                DIM,
            );
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                b"PING",
                false,
            );
        }
        self.target(
            Hit::PingOpen,
            Rect::new(MARGIN, 0, WIDE, kit::ROW),
            y + 4 + i32::from((DETAIL_ROWS - 2) * kit::ROW),
        );
        if let Some(r) = card.and_then(|c| c.row(DETAIL_ROWS - 1)) {
            let w = Rect::new(r.x, r.y, r.w - 140, r.h);
            kit::row_words(
                f,
                cx,
                w,
                0,
                b"Renew the address",
                b"Asks the router again now",
                b"",
                DIM,
            );
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                b"RENEW",
                false,
            );
        }
        self.target(
            Hit::Renew,
            Rect::new(MARGIN, 0, WIDE, kit::ROW),
            y + 4 + i32::from((DETAIL_ROWS - 1) * kit::ROW),
        );
        y + i32::from(DETAIL_ROWS * kit::ROW + 8) + 10
    }

    /// The networks: the joined and saved first, then by signal.
    fn nets_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32) -> i32 {
        if !self.wifi {
            return y;
        }
        self.head(f, cx, y, b"NETWORKS");
        y += 24;
        let mut order = [0u8; NETS];
        let mut n = 0;
        for (i, s) in self.nets.iter().enumerate() {
            if s.is_some() {
                order[n] = i as u8;
                n += 1;
            }
        }
        let rank = |i: u8| {
            let s = self.nets[usize::from(i)].as_ref().map_or((0, 0, 0), |s| {
                (u8::from(s.joined), u8::from(s.saved), s.bars)
            });
            core::cmp::Reverse(s)
        };
        order[..n].sort_unstable_by_key(|&i| (rank(i), i));
        let open_rows = |o: u8| {
            // its key row, and IP SETTINGS for one that joins or is joined
            let ip = self.nets[usize::from(o)].is_some_and(|n| n.fit == Fit::Joins || n.joined);
            1 + u16::from(ip)
        };
        let rows = n as u16
            + self
                .open
                .filter(|o| order[..n].contains(o))
                .map_or(0, open_rows);
        // the last row: a network added by hand (Windows Mobile's Add New)
        let rows = rows.max(1) + 1;
        let card = self.card(f, cx, y, rows);
        if n == 0
            && let Some(r) = card.and_then(|c| c.row(0))
        {
            let (what, note): (&[u8], &[u8]) = if self.scanning {
                (b"Listening for networks", b"Channel by channel, 1 to 11")
            } else {
                (
                    b"No networks heard",
                    b"Tap the switch off and on to look again",
                )
            };
            kit::row_words(f, cx, r, 0, what, note, b"", DIM);
        }
        let mut row = 0u16;
        for &i in &order[..n] {
            let Some(net) = self.nets[usize::from(i)] else {
                continue;
            };
            let ry = y + 4 + i32::from(row * kit::ROW);
            if let Some(r) = card.and_then(|c| c.row(row)) {
                self.net_row(f, cx, r, &net);
            }
            self.target(Hit::Net(i), Rect::new(MARGIN, 0, WIDE, kit::ROW), ry);
            row += 1;
            if self.open == Some(i) {
                if let Some(r) = card.and_then(|c| c.row(row)) {
                    self.net_detail(f, cx, r, &net);
                }
                // a key only where it does something (a network this X51v
                // can't join says why, with nothing to press)
                let ky = y + 4 + i32::from(row * kit::ROW);
                if net.fit == Fit::Joins || net.joined {
                    self.target(
                        Hit::NetKey(i),
                        Rect::new(MARGIN + WIDE - 120, 0, 120, kit::ROW),
                        ky,
                    );
                    row += 1;
                    // its address and name servers (Windows Mobile's
                    // Network Adapters, kept per network)
                    let ky = y + 4 + i32::from(row * kit::ROW);
                    if let Some(r) = card.and_then(|c| c.row(row)) {
                        kit::row_words(
                            f,
                            cx,
                            r,
                            12,
                            b"IP settings",
                            b"Its address and name servers",
                            b">",
                            DIM,
                        );
                    }
                    self.target(Hit::AddrOpen(i), Rect::new(MARGIN, 0, WIDE, kit::ROW), ky);
                }
                row += 1;
            }
        }
        if let Some(r) = card.and_then(|c| c.row(rows - 1)) {
            let w = Rect::new(r.x, r.y, r.w - 140, r.h);
            kit::row_words(
                f,
                cx,
                w,
                0,
                b"Add a network",
                b"By its name: a hidden one too",
                b"",
                DIM,
            );
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 136, r.y + 9, 124, 34),
                b"ADD",
                false,
            );
        }
        self.target(
            Hit::AddNet,
            Rect::new(MARGIN, 0, WIDE, kit::ROW),
            y + 4 + i32::from((rows - 1) * kit::ROW),
        );
        y + i32::from(rows * kit::ROW + 8) + 10
    }

    fn net_row(&self, f: &mut Frame, cx: &Ctx, r: Rect, net: &Net) {
        let sec: &[u8] = match net.security {
            Security::Open => b"Open",
            Security::Wep => b"WEP",
            Security::Wpa => b"WPA",
            Security::Wpa2 => b"WPA2",
            Security::Wpa3 => b"WPA3",
            Security::Other => b"Account sign-in or other",
        };
        let mut s = [0u8; 64];
        let n = match (net.fit, net.joined, net.saved) {
            (Fit::No11b, ..) => join(&mut s, &[b"Can't join: it needs 802.11g or newer"]),
            (Fit::WepRefused, ..) => join(&mut s, &[b"Not joined: WEP isn't safe"]),
            (Fit::WpaRefused, ..) => join(&mut s, &[b"Not joined: WPA (TKIP) isn't safe"]),
            (Fit::NoSuite, ..) => join(&mut s, &[b"Can't join: it needs an account sign-in"]),
            (Fit::Joins, true, _) => join(&mut s, &[b"Joined, ", sec]),
            (Fit::Joins, false, true) => join(&mut s, &[b"Saved, ", sec]),
            (Fit::Joins, false, false) if net.security == Security::Open => {
                join(&mut s, &[b"Open: others nearby can see it"])
            }
            (Fit::Joins, false, false) => join(&mut s, &[sec]),
        };
        let words = Rect::new(r.x, r.y, r.w - BARS_W - 8, r.h);
        let can = net.fit == Fit::Joins;
        kit::row_words(f, cx, words, 0, net.name(), &s[..n], b"", DIM);
        if net.joined {
            // The joined network's mark: a glow bar at its row's left.
            f.push(Cmd::Fill {
                r: Rect::new(r.x + 3, r.y + 10, 3, r.h - 20),
                color: FOCUS,
            });
        }
        bars(
            f,
            cx,
            Rect::new(r.x + r.w - BARS_W - 12, r.y + 14, BARS_W, 24),
            net.bars,
            can,
        );
    }

    /// An open network's details: what joining it means, and the key.
    fn net_detail(&self, f: &mut Frame, cx: &Ctx, r: Rect, net: &Net) {
        let mut since = [0u8; 48];
        let mut k = match net.since {
            Some(m) => join(
                &mut since,
                &[b"Joined since ", rp_app::clock::time(m, cx.clock12).get()],
            ),
            None => join(&mut since, &[b"Joined"]),
        };
        if let Some(a) = self.addr.filter(|_| net.joined) {
            let mut d = [0u8; 16];
            let m = dotted(a, &mut d);
            k += join(&mut since[k..], &[b", ", &d[..m]]);
        }
        let (note, key): (&[u8], &[u8]) = match (net.fit, net.joined, net.saved) {
            (Fit::No11b, ..) => (b"Turn on its router's 802.11b rates to join it", b""),
            (Fit::WepRefused | Fit::WpaRefused, ..) => {
                (b"Set its router to WPA2 or WPA3 to join it", b"")
            }
            (Fit::NoSuite, ..) => (b"It needs an account sign-in: not on this X51v", b""),
            (Fit::Joins, true, _) => (&since[..k], b"LEAVE"),
            (Fit::Joins, false, true) => (b"Joins by itself when near", b"FORGET"),
            (Fit::Joins, false, false) => (b"Its password once; kept on this X51v", b"JOIN"),
        };
        let room = if key.is_empty() { 0 } else { 112 };
        kit::row_words(
            f,
            cx,
            Rect::new(r.x, r.y, r.w - room, r.h),
            12,
            note,
            b"",
            b"",
            DIM,
        );
        if !key.is_empty() {
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - 108, r.y + 9, 96, 34),
                key,
                key == b"JOIN",
            );
        }
    }

    /// The devices: paired first, then found; and "find devices".
    /// The Bluetooth page's lists (R757, docs/design/bluetooth-rule0.md):
    /// MY DEVICES (each paired one: its state, a headset's CONNECT or
    /// DISCONNECT on its own row, a tap on the row opens its keys), then
    /// FOUND NEARBY (each found one with PAIR on its row; a headset's or
    /// mouse's pairing shown on that row with CANCEL beside it, never a
    /// page of words over the list; a failure said on the row with what
    /// to do), its last row the search's own key.
    fn devs_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32) -> i32 {
        if !self.bt {
            return y;
        }
        let place = self.in_place();
        let mut mine = [0u8; DEVS];
        let mut near = [0u8; DEVS];
        let (mut nm, mut nn) = (0usize, 0usize);
        for (i, d) in self.devs.iter().enumerate() {
            match d {
                Some(d) if d.paired => {
                    mine[nm] = i as u8;
                    nm += 1;
                }
                Some(_) => {
                    near[nn] = i as u8;
                    nn += 1;
                }
                None => {}
            }
        }
        let key_x = MARGIN + WIDE - SUB_KEY - 12;
        if nm > 0 {
            self.head(f, cx, y, b"MY DEVICES");
            y += 24;
            let rows: u16 = mine[..nm].iter().map(|&i| 1 + self.open_rows(i)).sum();
            let card = self.card(f, cx, y, rows);
            let mut row = 0u16;
            for &i in &mine[..nm] {
                let Some(d) = self.devs[usize::from(i)] else {
                    continue;
                };
                let ry = y + 4 + i32::from(row) * i32::from(kit::ROW);
                let link = linkable(&d);
                let open = self.open_rows(i) > 0;
                // the row's key is the stylus's shortcut while it is
                // closed; open, its own rows carry every key (the D-pad
                // walks them by Down)
                let key = link && !open;
                self.target(Hit::Dev(i), Rect::new(MARGIN, 0, WIDE, kit::ROW), ry);
                if let Some(r) = card.and_then(|c| c.row(row)) {
                    let mut s = [0u8; 64];
                    let mut p = [0u8; 4];
                    let state: &[u8] = if d.connected {
                        b"Connected"
                    } else if self.connecting == Some(d.id) {
                        b"Connecting..."
                    } else {
                        b"Not connected"
                    };
                    let bat: &[u8] = match d.battery {
                        Some(v) => percent(v, &mut p),
                        None => b"",
                    };
                    let comma: &[u8] = if bat.is_empty() { b"" } else { b", " };
                    let n = join(&mut s, &[kind_word(d.kind), b": ", state, comma, bat]);
                    // the arrow: there are keys under this row, FORGET
                    // among them (R804, os-0038: nothing on the row had
                    // said so)
                    let wide = r.w - ARROW - if key { SUB_KEY + 16 } else { 8 };
                    kit::arrow(f, r.x + wide + ARROW / 2, r.y + 23, !open, DIM);
                    kit::row_words(
                        f,
                        cx,
                        Rect::new(r.x, r.y, wide, r.h),
                        0,
                        dev_title(&d),
                        &s[..n],
                        b"",
                        if d.connected { FOCUS } else { DIM },
                    );
                    if key {
                        let word: &[u8] = if d.connected {
                            b"DISCONNECT"
                        } else {
                            b"CONNECT"
                        };
                        let kr = Rect::new(r.x + r.w - SUB_KEY - 12, r.y + 9, SUB_KEY, 34);
                        kit::gel(f, cx, kr, word, !d.connected);
                    }
                }
                if key {
                    let kr = Rect::new(key_x, 0, SUB_KEY + 12, kit::ROW);
                    self.stylus(Hit::DevLink(i), kr, ry);
                }
                row += 1;
                if !open {
                    continue;
                }
                // its keys: a headset's CONNECT or DISCONNECT and TEST, then
                // FORGET, asked once more (os-0025's headset was forgotten
                // by taps meant for its row, two seconds into its music)
                let full = Rect::new(MARGIN, 0, WIDE, kit::ROW);
                if link {
                    let ky = y + 4 + i32::from(row) * i32::from(kit::ROW);
                    if let Some(r) = card.and_then(|c| c.row(row)) {
                        let (note, word): (&[u8], &[u8]) = if d.kind != Kind::Headset {
                            (b"Disconnect: it stays paired", b"DISCONNECT")
                        } else if d.connected {
                            (b"Sound back to the X51v", b"DISCONNECT")
                        } else {
                            (b"The OS's sound plays here", b"CONNECT")
                        };
                        sub_key(f, cx, r, note, word);
                    }
                    self.target(Hit::DevLink(i), full, ky);
                    row += 1;
                }
                if link && d.kind == Kind::Headset {
                    let ky = y + 4 + i32::from(row) * i32::from(kit::ROW);
                    if let Some(r) = card.and_then(|c| c.row(row)) {
                        let note: &[u8] = if d.connected {
                            b"Test: a chime to hear it"
                        } else {
                            b"Test: connects it, then a chime"
                        };
                        sub_key(f, cx, r, note, b"TEST");
                    }
                    self.target(Hit::DevTest(i), full, ky);
                    row += 1;
                }
                // its services: a headset's buttons run the music, or not
                if d.kind == Kind::Headset && d.id != NO_ID {
                    let ky = y + 4 + i32::from(row) * i32::from(kit::ROW);
                    if let Some(r) = card.and_then(|c| c.row(row)) {
                        let (note, word): (&[u8], &[u8]) = if d.off & radio::BUTTONS_OFF == 0 {
                            (b"Its buttons play, pause and skip", b"ON")
                        } else {
                            (b"Its buttons do nothing here", b"OFF")
                        };
                        sub_key(f, cx, r, note, word);
                    }
                    self.target(Hit::DevButtons(i), full, ky);
                    row += 1;
                }
                // RENAME: the name typed in the row itself, SAVE to keep it
                let ky = y + 4 + i32::from(row) * i32::from(kit::ROW);
                if let Some(r) = card.and_then(|c| c.row(row)) {
                    match self.renaming.filter(|r| r.0 == i) {
                        Some((_, name, len)) => {
                            sub_key(f, cx, r, b"", b"SAVE");
                            let at = Rect::new(r.x + 4, r.y + 2, r.w - SUB_KEY - 24, r.h - 4);
                            let words = &name[..usize::from(len).min(32)];
                            kit::typed(f, cx, at, words, b"Its name", true);
                        }
                        None => sub_key(f, cx, r, b"Rename: the name shown here", b"RENAME"),
                    }
                }
                self.target(Hit::DevRename(i), full, ky);
                row += 1;
                let asked = self.forget_ask == Some(i);
                let ky = y + 4 + i32::from(row) * i32::from(kit::ROW);
                if let Some(r) = card.and_then(|c| c.row(row)) {
                    let note: &[u8] = if asked {
                        b"Sure? You'd pair it again to use it"
                    } else {
                        b"Forget: pair it again to use it"
                    };
                    sub_key(f, cx, r, note, b"FORGET");
                }
                self.target(Hit::DevForget(i), full, ky);
                row += 1;
                if asked {
                    let ky = y + 4 + i32::from(row) * i32::from(kit::ROW);
                    if let Some(r) = card.and_then(|c| c.row(row)) {
                        sub_key(f, cx, r, b"Keep it paired", b"KEEP");
                    }
                    self.target(Hit::DevKeep(i), full, ky);
                    row += 1;
                }
            }
            y += i32::from(rows * kit::ROW + 8) + 10;
        }
        self.head(
            f,
            cx,
            y,
            if self.searching {
                b"FOUND NEARBY: LOOKING..."
            } else {
                b"FOUND NEARBY"
            },
        );
        y += 24;
        let rows = nn as u16 + 1;
        let card = self.card(f, cx, y, rows);
        let mut row = 0u16;
        for &i in &near[..nn] {
            let Some(d) = self.devs[usize::from(i)] else {
                continue;
            };
            let ry = y + 4 + i32::from(row) * i32::from(kit::ROW);
            let mut s = [0u8; 64];
            let pairing = place.filter(|(p, _)| *p == i).map(|(_, st)| st);
            let (note, key, on, hit): (&[u8], &[u8], bool, Hit) = match pairing {
                Some(pair::Stage::Trying(k)) => {
                    let n = join(
                        &mut s,
                        &[b"Pairing: trying its PIN, ", &[b'1' + k], b" of 4"],
                    );
                    (&s[..n], b"CANCEL", false, Hit::PairKey(PairKey::Cancel))
                }
                Some(_) => (
                    b"Pairing...",
                    b"CANCEL",
                    false,
                    Hit::PairKey(PairKey::Cancel),
                ),
                None => {
                    let note: &[u8] = match self.failed.filter(|(p, _)| *p == i).map(|(_, w)| w) {
                        Some(pair::Why::WrongPin) => b"Couldn't pair: the PIN didn't match",
                        Some(pair::Why::TimedOut) => b"Couldn't pair: set it to pair, tap PAIR",
                        Some(pair::Why::NotOffered) => b"Can't pair: no use for it here yet",
                        _ if d.kind == Kind::Other => b"No use for it here yet",
                        _ if known(d.name()) => {
                            let n = join(&mut s, &[kind_word(d.kind), b": known to work here"]);
                            &s[..n]
                        }
                        _ => {
                            let n = join(&mut s, &[kind_word(d.kind), b": tap PAIR to use it"]);
                            &s[..n]
                        }
                    };
                    let key: &[u8] = if d.kind == Kind::Other { b"" } else { b"PAIR" };
                    (note, key, true, Hit::Dev(i))
                }
            };
            // the whole row is its key's (PAIR, or CANCEL while it pairs),
            // by the stylus and the D-pad's Enter alike
            self.target(hit, Rect::new(MARGIN, 0, WIDE, kit::ROW), ry);
            if let Some(r) = card.and_then(|c| c.row(row)) {
                let wide = if key.is_empty() {
                    r.w
                } else {
                    r.w - SUB_KEY - 16
                };
                kit::row_words(
                    f,
                    cx,
                    Rect::new(r.x, r.y, wide, r.h),
                    0,
                    dev_title(&d),
                    note,
                    b"",
                    DIM,
                );
                if !key.is_empty() {
                    kit::gel(
                        f,
                        cx,
                        Rect::new(r.x + r.w - SUB_KEY - 12, r.y + 9, SUB_KEY, 34),
                        key,
                        on,
                    );
                }
            }
            row += 1;
        }
        let ry = y + 4 + i32::from(row) * i32::from(kit::ROW);
        if let Some(r) = card.and_then(|c| c.row(row)) {
            let mut s = [0u8; 48];
            // what the search is doing, and what it found (an inquiry of
            // 5.12 s, then the names)
            let (title, note, key): (&[u8], &[u8], &[u8]) = if self.searching {
                (
                    b"Looking for devices",
                    b"Turn on pairing on your device",
                    b"STOP",
                )
            } else {
                match self.found_last {
                    Some(0) if nn == 0 => {
                        (b"Nothing found", b"Is it set to pair? Look again", b"LOOK")
                    }
                    Some(_) => {
                        let n = nn.min(99) as u8;
                        let d = [b'0' + n / 10 % 10, b'0' + n % 10];
                        let d = &d[usize::from(n < 10)..];
                        let w = join(&mut s, &[d, b" nearby: not yours? Look again"]);
                        (b"Look again", &s[..w], b"LOOK")
                    }
                    None => (b"Find devices", b"Headsets, keyboards, mice", b"LOOK"),
                }
            };
            kit::row_words(
                f,
                cx,
                Rect::new(r.x, r.y, r.w - SUB_KEY - 16, r.h),
                0,
                title,
                note,
                b"",
                DIM,
            );
            kit::gel(
                f,
                cx,
                Rect::new(r.x + r.w - SUB_KEY - 12, r.y + 9, SUB_KEY, 34),
                key,
                !self.searching,
            );
        }
        self.target(Hit::Pair, Rect::new(MARGIN, 0, WIDE, kit::ROW), ry);
        y += i32::from(rows * kit::ROW + 8) + 10;
        // the privacy word, once: under the list while the first pairing
        // runs, never a page in its way
        if place.is_some() && !self.notice_shown {
            let inner = WIDE - 8;
            kit::wrap(cx.fonts.label, pair::NOTICE.as_bytes(), inner, &mut |l| {
                if self.list.shows(self.view(), y, 20)
                    && let Ok(sy) = u16::try_from(y + 14)
                {
                    f.text(MARGIN + 4, sy, cx.fonts.label, DIM, l);
                }
                y += 20;
            });
            y += 10;
        }
        y
    }

    /// The rows an open paired device's keys take under it: a headset's
    /// CONNECT or DISCONNECT and TEST, then RENAME and FORGET (and KEEP
    /// while the forget is asked).
    fn open_rows(&self, i: u8) -> u16 {
        match self.devs[usize::from(i)] {
            Some(d) if d.paired && self.dev_open == Some(i) => {
                2 + u16::from(linkable(&d))
                    + u16::from(linkable(&d) && d.kind == Kind::Headset)
                    + u16::from(d.kind == Kind::Headset && d.id != NO_ID)
                    + u16::from(self.forget_ask == Some(i))
            }
            _ => 0,
        }
    }

    /// The name typed kept: shown at once, and the OS asked to keep it with
    /// the device's bond (its paired row comes again with it). An empty
    /// name keeps the old one.
    fn rename_save(&mut self) {
        let Some((i, name, len)) = self.renaming.take() else {
            return;
        };
        if len == 0 {
            return;
        }
        if let Some(d) = self.devs[usize::from(i)]
            .as_mut()
            .filter(|d| d.paired && d.id != NO_ID)
        {
            d.name = name;
            d.len = len;
            let id = d.id;
            self.ask(radio::Ask::Rename { id, name, len });
        }
    }

    /// A target for the stylus alone: a row's shortcut key, whose row is
    /// the D-pad's.
    fn stylus(&mut self, h: Hit, r: Rect, y: i32) {
        let view = self.view();
        let bottom = i32::from(view.y) + i32::from(view.h);
        if y + i32::from(r.h) > i32::from(view.y)
            && y < bottom
            && let Ok(sy) = u16::try_from(y.max(0))
        {
            self.hits
                .add(Rect::new(r.x, sy, r.w, r.h).intersect(&view), h);
        }
    }

    /// A pairing shown on its device's row (R757): a headset's or mouse's,
    /// while its fixed PINs are tried. A keyboard's PIN and a PIN asked of
    /// the user keep their page.
    fn in_place(&self) -> Option<(u8, pair::Stage)> {
        let (i, flow) = self.pairing.as_ref()?;
        let d = self.devs[usize::from(*i)]?;
        (d.kind != Kind::Keyboard
            && matches!(flow.stage(), pair::Stage::Notice | pair::Stage::Trying(_)))
        .then_some((*i, flow.stage()))
    }

    /// A headset's or mouse's pairing over: its row says how (R757), the
    /// list stays.
    fn settle(&mut self) {
        let Some((i, flow)) = self.pairing else {
            return;
        };
        let Some(d) = self.devs[usize::from(i)] else {
            return;
        };
        if d.kind == Kind::Keyboard {
            return;
        }
        match flow.stage() {
            pair::Stage::Paired => self.failed = None,
            pair::Stage::Failed(pair::Why::Cancelled) => self.failed = None,
            pair::Stage::Failed(w) => self.failed = Some((i, w)),
            _ => return,
        }
        self.pairing = None;
        self.notice_shown = true;
        self.focus.clear();
    }

    fn tap(&mut self, h: Hit) -> Reply {
        match h {
            Hit::Switch(Radio::WiFi) => {
                self.wifi = !self.wifi;
                self.wifi_going = Some(self.wifi);
                self.ask(radio::Ask::WifiPower(self.wifi));
                if self.wifi {
                    // (its list wants every channel: ADR-0041 R16)
                    self.ask(radio::Ask::WifiScan);
                    self.scan_begins();
                    self.scanning = true;
                } else {
                    self.scanning = false;
                    self.addr = None;
                    self.joined(b"", 0);
                }
            }
            Hit::NetKey(i) => {
                let Some(net) = self.nets[usize::from(i)] else {
                    return Reply::Redraw;
                };
                match (net.fit, net.joined, net.saved) {
                    (_, true, _) => self.disconnect(),
                    // FORGET: never joined by itself again
                    (_, false, true) => {
                        self.ask(radio::Ask::WifiForget {
                            name: net.name,
                            len: net.len,
                        });
                        if let Some(n) = self.nets[usize::from(i)].as_mut() {
                            n.saved = false;
                        }
                        if self.left.is_some_and(|l| l.name() == net.name()) {
                            self.left = None;
                        }
                        self.open = None;
                    }
                    (Fit::Joins, false, false) if net.security == Security::Open => {
                        self.join_now(net, &[]);
                    }
                    (Fit::Joins, false, false) => {
                        self.joining = Some(Joining::of(net));
                        self.focus.clear();
                        self.list.top();
                    }
                    // not joinable: the details say why; no key
                    _ => {}
                }
            }
            Hit::JoinField => {
                if let Some(j) = self.joining.as_mut() {
                    j.on_name = false;
                }
            }
            Hit::JoinShow => {
                if let Some(j) = self.joining.as_mut() {
                    j.show = !j.show;
                }
            }
            Hit::JoinGo => self.join_typed(),
            Hit::AddNet => {
                self.joining = Some(Joining::by_hand());
                self.open = None;
                self.focus.clear();
                self.list.top();
            }
            Hit::AddName => {
                if let Some(j) = self.joining.as_mut() {
                    j.on_name = true;
                }
            }
            Hit::AddHidden => {
                if let Some(j) = self.joining.as_mut() {
                    j.hidden = !j.hidden;
                }
            }
            Hit::Details => {
                self.details = !self.details;
                if self.details {
                    self.ask(radio::Ask::WifiInfo);
                }
            }
            Hit::PingOpen => {
                let mut p = Pinging {
                    addr: [0; 15],
                    alen: 0,
                    replies: None,
                    done: false,
                    bad: false,
                    typing: true,
                };
                // the router to start with: the first thing to ping
                if let Some(r) = self.info.map(|i| i.router).filter(|r| *r != [0; 4]) {
                    let mut d = [0u8; 16];
                    let m = dotted(r, &mut d).min(15);
                    p.addr[..m].copy_from_slice(&d[..m]);
                    p.alen = m as u8;
                }
                self.pinging = Some(p);
                self.focus.clear();
                self.list.top();
            }
            Hit::PingField => {
                if let Some(p) = self.pinging.as_mut() {
                    p.typing = true;
                }
            }
            Hit::PingGo => self.ping_go(),
            Hit::AddrOpen(i) => {
                let Some(net) = self.nets[usize::from(i)] else {
                    return Reply::Redraw;
                };
                self.addressing = Some(Addressing {
                    name: net.name,
                    len: net.len,
                    by_hand: false,
                    text: [[0; 15]; 5],
                    lens: [0; 5],
                    proxy: [0; radio::PROXY_HOST],
                    plen: 0,
                    port: [0; 5],
                    port_len: 0,
                    at: 3,
                    bad: 0,
                    saved: false,
                });
                self.ask(radio::Ask::WifiAddressOf {
                    name: net.name,
                    len: net.len,
                });
                self.focus.clear();
                self.list.top();
            }
            Hit::AddrMode => {
                if let Some(a) = self.addressing.as_mut() {
                    a.by_hand = !a.by_hand;
                    a.bad = 0;
                    a.saved = false;
                    a.at = if a.by_hand { 0 } else { 3 };
                }
            }
            Hit::AddrField(k) => {
                if let Some(a) = self.addressing.as_mut() {
                    a.at = k.min(LAST_FIELD);
                }
            }
            Hit::AddrSave => self.addr_save(),
            Hit::Renew => {
                if self.joined_net().is_some() {
                    self.ask(radio::Ask::WifiRenew);
                }
            }
            Hit::Link => {
                if self.joined_net().is_some() {
                    self.disconnect();
                } else if let Some(t) = self.trying {
                    if self.refused.is_some() {
                        // TRY AGAIN: the password page again (an open
                        // network straight away)
                        self.refused = None;
                        if t.security == Security::Open {
                            self.join_now(t, &[]);
                        } else {
                            self.joining = Some(Joining::of(t));
                            self.focus.clear();
                            self.list.top();
                        }
                    } else {
                        // CANCEL a join under way: never joined, so not kept
                        self.ask(radio::Ask::WifiForget {
                            name: t.name,
                            len: t.len,
                        });
                        self.trying = None;
                        self.scanning = false;
                    }
                } else if self.left.is_some() {
                    self.ask(radio::Ask::WifiJoin);
                    self.scanning = true;
                }
            }
            Hit::Check => {
                if self.joined_net().is_some() && self.check != Check::Running {
                    self.check = Check::Running;
                    self.ask(radio::Ask::WifiCheck);
                }
            }
            Hit::Switch(Radio::Bluetooth) => {
                self.bt = !self.bt;
                self.bt_going = Some(self.bt);
                self.ask(radio::Ask::Power(self.bt));
            }
            Hit::Chip(r) => {
                if self.tab != r {
                    self.show_tab(r);
                    self.focus.clear();
                }
            }
            Hit::Net(i) => self.open = if self.open == Some(i) { None } else { Some(i) },
            Hit::Dev(i) => match self.devs[usize::from(i)] {
                // one pairing at a time: a second row waits for it
                Some(d) if !d.paired && self.pairing.is_none() => self.start_pairing(i),
                Some(d) if !d.paired => {}
                // a paired headset not connected: the tap connects it, its
                // keys opening under it to show it on its way (kit os-0041:
                // CONNECT was a key seen only once the row was opened, two
                // taps away); Windows Mobile's Bluetooth manager connects
                // on the device's own tap the same way
                Some(d)
                    if linkable(&d)
                        && !d.connected
                        && d.id != NO_ID
                        && self.connecting != Some(d.id)
                        && self.dev_open != Some(i) =>
                {
                    self.forget_ask = None;
                    self.dev_open = Some(i);
                    self.connecting = Some(d.id);
                    self.ask(radio::Ask::Connect(d.id));
                }
                // a paired device: its keys open under it, or close
                Some(_) => {
                    self.forget_ask = None;
                    self.dev_open = if self.dev_open == Some(i) {
                        None
                    } else {
                        Some(i)
                    };
                }
                None => {}
            },
            // a paired headset: connected for the OS's sound, or let go; a
            // keyboard or controller only let go (it calls in by itself)
            Hit::DevLink(i) => match self.devs[usize::from(i)] {
                // one on its way: a second tap waits for it (R725: kit
                // os-0020's repeated taps each failed and said paired)
                Some(d) if self.connecting == Some(d.id) && !d.connected => {}
                Some(d) if d.paired && linkable(&d) => {
                    if d.connected {
                        self.ask(radio::Ask::Disconnect(d.id));
                    } else {
                        self.connecting = Some(d.id);
                        self.ask(radio::Ask::Connect(d.id));
                    }
                }
                _ => {}
            },
            // asked once more (R757: os-0025's headset forgotten by taps
            // meant for its row, two seconds into its music)
            Hit::DevForget(i) if self.forget_ask != Some(i) => self.forget_ask = Some(i),
            Hit::DevForget(i) => {
                self.forget_ask = None;
                if let Some(d) = self.devs[usize::from(i)].filter(|d| d.paired && d.id != NO_ID) {
                    self.dev_open = None;
                    self.forgetting = Some(d.id);
                    self.ask(radio::Ask::Forget(d.id));
                }
            }
            Hit::DevKeep(_) => self.forget_ask = None,
            Hit::DevRename(i) => {
                if self.renaming.is_some_and(|r| r.0 == i) {
                    self.rename_save();
                } else if let Some(d) = self.devs[usize::from(i)].filter(|d| d.paired) {
                    let mut name = [0u8; 32];
                    let n = d.name().len().min(32);
                    name[..n].copy_from_slice(&d.name()[..n]);
                    self.forget_ask = None;
                    self.renaming = Some((i, name, n as u8));
                }
            }
            Hit::DevButtons(i) => {
                if let Some(d) = self.devs[usize::from(i)]
                    .as_mut()
                    .filter(|d| d.paired && d.id != NO_ID)
                {
                    d.off ^= radio::BUTTONS_OFF;
                    let (id, off) = (d.id, d.off);
                    self.ask(radio::Ask::Services { id, off });
                }
            }
            Hit::DevTest(i) => match self.devs[usize::from(i)] {
                Some(d) if d.paired && !d.connected && d.id != NO_ID => {
                    self.connecting = Some(d.id);
                    self.test_owed = Some(d.id);
                    self.ask(radio::Ask::Connect(d.id));
                }
                _ => self.ask(radio::Ask::TestSound),
            },
            Hit::PairKey(k) => self.pair_key(k),
            Hit::File(k) => self.file_key(k),
            // Again while it looks: stop.
            Hit::Pair if self.searching => {
                self.searching = false;
                self.ask(radio::Ask::Stop);
            }
            Hit::Pair => self.search(),
            Hit::Dock => {}
            Hit::Doze => {
                self.doze = self.doze.next();
                self.ask(radio::Ask::WifiDoze(Some(self.doze)));
            }
        }
        Reply::Redraw
    }

    fn key(&mut self, k: Key) -> Reply {
        match k {
            Key::Up | Key::Down | Key::Left | Key::Right => {
                // Pairing (and a file offered) holds the page: left and
                // right move across its keys instead of changing the page.
                if self.layout == Layout::Tabs
                    && self.pairing.is_none()
                    && self.offer.is_none()
                    && matches!(k, Key::Left | Key::Right)
                {
                    let r = if k == Key::Left {
                        Radio::WiFi
                    } else {
                        Radio::Bluetooth
                    };
                    if r != self.tab {
                        return self.tap(Hit::Chip(r));
                    }
                }
                if !self.focus.step(k, self.nav.rects()) {
                    return Reply::Nothing;
                }
                if let Some(r) = self.focus.rect() {
                    let lift = 30_000;
                    let y = i32::from(r.y) + self.top + lift;
                    let view = self.view();
                    if let Ok(sy) = u16::try_from(y) {
                        let screen = Rect::new(r.x, sy, r.w, r.h);
                        let v = Rect::new(view.x, view.y + lift as u16, view.w, view.h);
                        let d = self.list.reveal(screen, v);
                        self.top -= d;
                    }
                }
                Reply::Redraw
            }
            Key::Enter => {
                let Some((x, y)) = self.focus.point() else {
                    self.focus.step(Key::Down, self.nav.rects());
                    return Reply::Redraw;
                };
                match self.nav.at(x, y) {
                    Some(h) => self.tap(h),
                    None => Reply::Nothing,
                }
            }
            // R867: Back declines a file, cancels a pairing (Done once it
            // is over), and closes what is up; on the main screen the app
            // is minimized
            Key::SoftLeft if self.offer.is_some() => {
                self.file_key(if self.offer_over() {
                    FileKey::Done
                } else {
                    FileKey::Decline
                });
                Reply::Redraw
            }
            Key::SoftRight if self.offer.is_some() && self.offer_over() => {
                self.file_key(FileKey::Done);
                Reply::Redraw
            }
            Key::SoftLeft if self.pairing.is_some() => {
                self.pair_key(if self.pairing_over() {
                    PairKey::Done
                } else {
                    PairKey::Cancel
                });
                Reply::Redraw
            }
            Key::SoftRight if self.pairing.is_some() && self.pairing_over() => {
                self.pair_key(PairKey::Done);
                Reply::Redraw
            }
            Key::SoftLeft if self.renaming.is_some() => {
                self.renaming = None;
                Reply::Redraw
            }
            Key::SoftLeft if self.joining.is_some() => {
                self.join_cancel();
                Reply::Redraw
            }
            Key::SoftLeft if self.pinging.is_some() => {
                self.pinging = None;
                Reply::Redraw
            }
            Key::SoftLeft if self.addressing.is_some() => {
                self.addressing = None;
                Reply::Redraw
            }
            Key::SoftLeft => Reply::Close,
            // Scan: Bluetooth's devices looked for on its page, else the
            // networks heard again (Wi-Fi switched on first)
            Key::SoftRight
                if self.offer.is_none()
                    && self.pairing.is_none()
                    && self.joining.is_none()
                    && self.renaming.is_none()
                    && self.pinging.is_none()
                    && self.addressing.is_none() =>
            {
                if self.layout == Layout::Tabs && self.tab == Radio::Bluetooth {
                    self.search();
                } else {
                    self.rescan();
                }
                Reply::Redraw
            }
            Key::SoftRight | Key::App => Reply::Nothing,
        }
    }

    /// The focus ring, where the focused target shows.
    fn ring(&self, f: &mut Frame) {
        let Some(r) = self.focus.rect() else { return };
        let y = i32::from(r.y) + self.top;
        let view = self.view();
        let Ok(sy) = u16::try_from(y) else { return };
        if y + i32::from(r.h) <= i32::from(view.y) || y >= i32::from(view.y + view.h) {
            return;
        }
        let s = Rect::new(r.x, sy, r.w, r.h);
        let outer = f.clip_now();
        f.clip(Some(view.intersect(&outer)));
        for g in [1u16, 2] {
            f.push(Cmd::Outline {
                r: Rect::new(
                    s.x.saturating_sub(g),
                    s.y.saturating_sub(g),
                    s.w + 2 * g,
                    s.h + 2 * g,
                ),
                color: FOCUS,
            });
        }
        f.clip(Some(outer));
    }
}

/// A signal's bars in `r`: four, rising, the first `n` lit (in the
/// focus's blue when the network can be joined, dim when it can't).
fn bars(f: &mut Frame, cx: &Ctx, r: Rect, n: u8, can: bool) {
    let lit: Argb = if can { FOCUS } else { DIM };
    for k in 0..4u16 {
        let h = 6 + k * 6;
        let b = Rect::new(r.x + k * 10, r.y + r.h - h, 7, h);
        let c = if k < u16::from(n) {
            lit
        } else {
            kit::track(cx)
        };
        f.push(Cmd::Fill { r: b, color: c });
    }
}

impl Program for Wireless {
    /// Kept warm (R779 M5b): on the page the opening names, as a fresh
    /// one (Settings' Bluetooth row: Bluetooth; any other: Wi-Fi), the
    /// rest (a search, a list) where it was.
    fn reopen(&mut self, intent: u8) -> bool {
        match intent {
            0 => self.show_tab(Radio::WiFi),
            rp_app::INTENT_BLUETOOTH => self.show_tab(Radio::Bluetooth),
            _ => return false,
        }
        true
    }
    fn title(&self) -> &'static str {
        "Wireless"
    }
    /// Its rows say every radio step (looking, pairing, connected): the
    /// OS's toast stays down while it is up (R757).
    fn shows_radios(&self) -> bool {
        true
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        // R867: Back left on every screen (it declines, cancels or
        // closes what is up, and on the main screen minimizes); the main
        // action right
        if self.offer.is_some() {
            return ("Back", if self.offer_over() { "Done" } else { "" });
        }
        if self.joining.is_some()
            || self.renaming.is_some()
            || self.pinging.is_some()
            || self.addressing.is_some()
        {
            return ("Back", "");
        }
        if self.pairing.is_some() {
            return ("Back", if self.pairing_over() { "Done" } else { "" });
        }
        ("Back", "Scan")
    }

    fn accent(&self) -> Option<Argb> {
        Some(tint::WEATHER)
    }

    fn keyboard(&self) -> Option<rp_app::Field> {
        if self.renaming.is_some() {
            Some(rp_app::Field::Line)
        } else if let Some(j) = self.joining {
            Some(if j.on_name {
                rp_app::Field::Line
            } else {
                rp_app::Field::Password
            })
        } else if self
            .addressing
            .is_some_and(|a| usize::from(a.at) == PROXY_FIELD)
        {
            Some(rp_app::Field::Line)
        } else if self.addressing.is_some_and(|a| a.by_hand || a.at >= 3) {
            Some(rp_app::Field::Number)
        } else {
            self.pinging
                .filter(|p| p.typing)
                .map(|_| rp_app::Field::Number)
        }
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        // the target the D-pad is on, followed wherever this draw puts it
        let held = self.nav.held(&self.focus);
        self.hits.clear();
        self.nav.clear();
        let mut s = [0u8; 64];
        let summary = self.summary(&mut s);
        kit::large_title(f, cx, 36, b"Wireless", summary, tint::WEATHER);
        if self.layout == Layout::Tabs {
            let chosen = usize::from(self.tab == Radio::Bluetooth);
            kit::chips(
                f,
                cx,
                CHIPS,
                &[b"WI-FI", b"BLUETOOTH"],
                chosen,
                tint::WEATHER,
            );
            for (i, r) in [Radio::WiFi, Radio::Bluetooth].into_iter().enumerate() {
                let c = kit::chip(CHIPS, 2, i);
                self.hits.add(c, Hit::Chip(r));
            }
        }
        let view = self.view();
        if let Some(px) = self.start.take() {
            // room for the offset until this draw fits the list to its
            // height (which clamps it)
            self.list.scroll.set_max(u16::MAX);
            self.list.scroll.set(px);
        }
        let outer = self.list.window(f, view);
        let top = i32::from(view.y) - self.list.offset();
        self.top = top;
        let mut y = top + 4;
        let radios: &[Radio] = match self.layout {
            Layout::OnePage => &[Radio::WiFi, Radio::Bluetooth],
            Layout::Tabs if self.tab == Radio::WiFi => &[Radio::WiFi],
            Layout::Tabs => &[Radio::Bluetooth],
        };
        for &r in radios {
            if self.layout == Layout::OnePage {
                self.head(
                    f,
                    cx,
                    y,
                    if r == Radio::WiFi {
                        b"WI-FI"
                    } else {
                        b"BLUETOOTH"
                    },
                );
                y += 24;
            }
            if r == Radio::Bluetooth && self.offer.is_some() {
                // An incoming file takes the Bluetooth page, as pairing.
                if self.layout == Layout::OnePage {
                    y = self.radio_part(f, cx, y, r);
                }
                y = self.offer_part(f, cx, y);
                continue;
            }
            if r == Radio::Bluetooth && self.pairing.is_some() && self.in_place().is_none() {
                // Pairing takes the Bluetooth page (its switch stays on
                // layout A's one page).
                if self.layout == Layout::OnePage {
                    y = self.radio_part(f, cx, y, r);
                }
                y = self.pair_part(f, cx, y);
                continue;
            }
            if r == Radio::WiFi && self.pinging.is_some() {
                if self.layout == Layout::OnePage {
                    y = self.radio_part(f, cx, y, r);
                }
                y = self.ping_part(f, cx, y);
                continue;
            }
            if r == Radio::WiFi && self.addressing.is_some() {
                if self.layout == Layout::OnePage {
                    y = self.radio_part(f, cx, y, r);
                }
                y = self.addr_part(f, cx, y);
                continue;
            }
            if r == Radio::WiFi && self.joining.is_some() {
                // JOIN's password takes the Wi-Fi page, as pairing does
                // Bluetooth's
                if self.layout == Layout::OnePage {
                    y = self.radio_part(f, cx, y, r);
                }
                y = self.join_part(f, cx, y);
                continue;
            }
            // the hero over Wi-Fi's page (layout A: one, over both); on
            // Bluetooth's it follows the lists (R757: kit os-0026 found the
            // A50, but FOUND NEARBY lay under the screen's foot below the
            // hero and no pairing was ever asked: iOS and Android open on
            // the switch and the devices)
            if r == Radio::WiFi {
                y = self.hero_part(f, cx, y, r);
            }
            y = self.radio_part(f, cx, y, r);
            y = match r {
                Radio::WiFi => {
                    let y = self.link_part(f, cx, y);
                    self.nets_part(f, cx, y)
                }
                Radio::Bluetooth => self.devs_part(f, cx, y),
            };
            if r == Radio::Bluetooth && self.layout == Layout::Tabs && self.bt {
                y = self.hero_part(f, cx, y, r);
            }
        }
        self.list.fit((y - top) as u16, view.h);
        self.list.close(f, cx, view, outer);
        self.nav.follow(&mut self.focus, held);

        self.ring(f);
    }

    fn radio_ask(&mut self) -> Option<radio::Ask> {
        radio::take_ask(&mut self.asks)
    }

    fn radio(&mut self, n: radio::Note, cx: &Ctx) -> Reply {
        self.minute = cx.now.minute;
        // an offer the shell says again each pass: redrawn once
        if let radio::Note::FileOffered {
            from,
            from_len,
            name,
            name_len,
            len,
        } = n
        {
            let from = &from[..usize::from(from_len).min(32)];
            let name = &name[..usize::from(name_len).min(radio::FILE_NAME)];
            return if self.file_offered(from, name, len) {
                Reply::Redraw
            } else {
                Reply::Nothing
            };
        }
        self.radio_note(n);
        Reply::Redraw
    }

    fn quick(&self) -> bool {
        self.list.moving()
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        if let Event::Key(k) = e {
            return self.key(k);
        }
        if let Some(a) = self.addressing.as_mut() {
            let k = usize::from(a.at.min(LAST_FIELD));
            match e {
                Event::Char(c) => {
                    if (a.by_hand || k >= 3) && a.push(k, c) {
                        a.bad &= !(1 << k) & !BAD_SUBNET;
                        a.saved = false;
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    a.pop(k);
                    a.saved = false;
                    return Reply::Redraw;
                }
                // DONE: the next field, SAVE after the last
                Event::Done => {
                    if k < usize::from(LAST_FIELD) {
                        a.at += 1;
                    } else {
                        self.addr_save();
                    }
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        if let Some((_, name, len)) = self.renaming.as_mut() {
            match e {
                Event::Char(c) => {
                    let mut n = usize::from(*len);
                    if c >= ' ' && rp_app::words::put(name, &mut n, c) {
                        *len = n as u8;
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    *len = rp_app::words::back(name, usize::from(*len)) as u8;
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.rename_save();
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        if let Some(p) = self.pinging.as_mut() {
            match e {
                Event::Char(c) => {
                    if usize::from(p.alen) < p.addr.len() && (c.is_ascii_digit() || c == '.') {
                        p.addr[usize::from(p.alen)] = c as u8;
                        p.alen += 1;
                        p.bad = false;
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    p.alen = p.alen.saturating_sub(1);
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.ping_go();
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        if let Some(j) = self.joining.as_mut()
            && j.on_name
        {
            match e {
                Event::Char(c) => {
                    let mut n = usize::from(j.net.len);
                    if c >= ' ' && rp_app::words::put(&mut j.net.name[..32], &mut n, c) {
                        j.net.len = n as u8;
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    j.net.len = rp_app::words::back(&j.net.name, usize::from(j.net.len)) as u8;
                    return Reply::Redraw;
                }
                // the name typed: on to the password
                Event::Done => {
                    j.on_name = false;
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        if let Some(j) = self.joining.as_mut() {
            match e {
                Event::Char(c) => {
                    if usize::from(j.plen) < radio::PASS && (' '..='~').contains(&c) {
                        j.pass[usize::from(j.plen)] = c as u8;
                        j.plen += 1;
                    }
                    return Reply::Redraw;
                }
                Event::Delete => {
                    if j.plen > 0 {
                        j.plen -= 1;
                        j.pass[usize::from(j.plen)] = 0;
                    }
                    return Reply::Redraw;
                }
                Event::Done => {
                    self.join_typed();
                    return Reply::Redraw;
                }
                _ => {}
            }
        }
        if let Event::PenDown { x, y } = e
            && let Some(h @ Hit::Chip(_)) = self.hits.at(x, y)
        {
            return self.tap(h);
        }
        match self.list.event(e, self.view(), cx.ms) {
            Answer::Tap(x, y) => {
                self.focus.clear();
                match self.hits.at(x, y) {
                    Some(h) => self.tap(h),
                    None => Reply::Nothing,
                }
            }
            Answer::Moved if self.list.moving() => Reply::Animate,
            Answer::Moved => Reply::Redraw,
            Answer::Nothing | Answer::Not => Reply::Nothing,
        }
    }
}

/// A key on the pairing page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PairKey {
    /// Past the notice.
    Continue,
    /// Stop pairing.
    Cancel,
    /// Back to the devices.
    Done,
    /// A keyboard's next try (a new PIN).
    Again,
    /// Send the PIN typed.
    Send,
    /// A digit of the device's PIN.
    Digit(u8),
    /// Take the last digit back.
    Erase,
}

/// The pairing page's keypad: three across, four down.
const PAD: [&[u8]; 11] = [
    b"1", b"2", b"3", b"4", b"5", b"6", b"7", b"8", b"9", b"DEL", b"0",
];
const PAD_H: u16 = 40;
const PAD_GAP: u16 = 6;

impl Wireless {
    /// Fresh random bytes from the OS's generator, for a keyboard's next
    /// PIN (the radio service gives them when a pairing starts and after
    /// each try).
    pub fn random(&mut self, b: [u8; 32]) {
        self.fresh = Some(b);
    }

    /// Starts pairing device `i` (the notice first).
    pub fn start_pairing(&mut self, i: u8) {
        if let Some(d) = self.devs.get(usize::from(i)).copied().flatten() {
            self.pairing = Some((i, pair::Flow::new(d.kind)));
            self.failed = None;
            self.sent = false;
            self.paged = None;
            if self.searching {
                self.searching = false;
                self.ask(radio::Ask::Stop);
            }
            if d.kind == Kind::Keyboard && self.fresh.is_none() {
                self.ask(radio::Ask::Random);
            }
            self.focus.clear();
            self.list.top();
            // a headset or mouse found in pairing mode pairs at once: its
            // PINs are the common fixed ones, nothing for the user to do
            // (R725; the notice stays on screen as it tries them)
            if matches!(d.kind, Kind::Headset | Kind::Mouse | Kind::Controller) {
                self.pair_key(PairKey::Continue);
            }
            // nothing to pair it for: said on its row at once
            self.settle();
        }
    }

    /// The pairing now: the device's name, the PIN to give the radio (empty
    /// while the owner is still typing the device's own) and the stage
    /// (the radio service's view).
    #[must_use]
    pub fn pairing(&self) -> Option<(&[u8], &[u8], pair::Stage)> {
        let (i, flow) = self.pairing.as_ref()?;
        let d = self.devs[usize::from(*i)].as_ref()?;
        // The owner's own PIN only once PAIR is pressed.
        let pin = if flow.stage() == pair::Stage::AskPin && !self.sent {
            &[][..]
        } else {
            flow.pin()
        };
        Some((d.name(), pin, flow.stage()))
    }

    /// The radio's word on the pairing: paired (the device marked
    /// paired), the PIN refused, or no answer.
    pub fn pair_result(&mut self, r: PairResult) {
        let Some((i, flow)) = self.pairing.as_mut() else {
            return;
        };
        match r {
            PairResult::Paired => {
                flow.paired();
                if flow.stage() == pair::Stage::Paired
                    && let Some(d) = self.devs[usize::from(*i)].as_mut()
                {
                    d.paired = true;
                    // its bond's number comes with the OS's next note
                    self.numbered = Some(*i);
                    // a headset: the pairing page closes and its row
                    // connects it, in place (R725)
                    if d.kind == Kind::Headset {
                        let row = *i;
                        self.connect_after = Some(row);
                        self.connecting = Some(d.id);
                        self.pairing = None;
                        self.focus.clear();
                        return;
                    }
                }
            }
            PairResult::WrongPin => {
                flow.wrong_pin();
                self.sent = false;
            }
            PairResult::TimedOut => flow.timed_out(),
        }
        let keyboard = self.devs[usize::from(*i)].is_some_and(|d| d.kind == Kind::Keyboard);
        if r == PairResult::WrongPin && keyboard && self.fresh.is_none() {
            self.ask(radio::Ask::Random);
        }
        self.page();
        self.settle();
    }

    /// A key on the pairing page.
    pub fn pair_key(&mut self, k: PairKey) {
        let Some((i, _)) = self.pairing else {
            return;
        };
        let keyboard = self.devs[usize::from(i)].is_some_and(|d| d.kind == Kind::Keyboard);
        let fresh = self.fresh.take();
        let mut used = false;
        let Some((_, flow)) = self.pairing.as_mut() else {
            return;
        };
        match k {
            PairKey::Continue | PairKey::Again => match (keyboard, fresh.as_ref()) {
                (true, Some(b)) => {
                    flow.proceed(b);
                    used = true;
                }
                // A keyboard waits for the radio service's fresh bytes: no
                // PIN is ever drawn from anything else.
                (true, None) => {}
                // A fixed-PIN kind draws nothing.
                (false, _) => flow.proceed(&[0; 32]),
            },
            PairKey::Cancel => flow.cancel(),
            PairKey::Done => {
                self.pairing = None;
                self.focus.clear();
            }
            PairKey::Send => self.sent = flow.ready(),
            PairKey::Digit(d) => {
                flow.digit(d);
                self.sent = false;
            }
            PairKey::Erase => {
                flow.erase();
                self.sent = false;
            }
        }
        if !used {
            self.fresh = fresh;
        }
        if k == PairKey::Cancel {
            self.ask(radio::Ask::Stop);
        }
        self.page();
        self.settle();
    }

    /// The radio asked to pair when the flow has a PIN to try that it
    /// wasn't yet asked with: a keyboard's shown PIN, each fixed PIN of a
    /// headset or mouse, the once PAIR is pressed.
    fn page(&mut self) {
        let Some((i, flow)) = self.pairing else {
            return;
        };
        let stage = flow.stage();
        let ready = match stage {
            pair::Stage::Typing | pair::Stage::Trying(_) => true,
            pair::Stage::AskPin => self.sent,
            _ => false,
        };
        let pin = flow.pin();
        if !ready || pin.is_empty() {
            return;
        }
        let Some(d) = self.devs[usize::from(i)] else {
            return;
        };
        let mut p = [0u8; radio::PIN];
        let len = pin.len().min(radio::PIN);
        p[..len].copy_from_slice(&pin[..len]);
        let key = (stage, p, len as u8);
        if self.paged == Some(key) || d.id == NO_ID {
            return;
        }
        self.paged = Some(key);
        self.ask(radio::Ask::Pair {
            id: d.id,
            pin: radio::Hidden(p),
            len: len as u8,
        });
    }

    /// Scan: the networks heard again, Wi-Fi switched on first if off.
    fn rescan(&mut self) {
        if !self.wifi {
            self.wifi = true;
            self.ask(radio::Ask::WifiPower(true));
        }
        self.ask(radio::Ask::WifiScan);
        self.scan_begins();
        self.scanning = true;
    }

    /// Looks for devices in pairing mode (the radio switched on first).
    fn search(&mut self) {
        if !self.bt {
            self.bt = true;
            self.ask(radio::Ask::Power(true));
        }
        self.searching = true;
        self.found_last = None;
        self.search_rows_dropped();
        self.ask(radio::Ask::Search);
    }

    /// The last search's devices let go: their numbers were that search's
    /// (the service's list starts again with each search and with the
    /// radio), so a row kept would pair "no such device in the search"
    /// (kit os-0041: the A50's row asked five times after the radio was
    /// switched off and on). Paired devices stay, as Wi-Fi's saved
    /// networks do in [`Wireless::scan_begins`].
    fn search_rows_dropped(&mut self) {
        for s in &mut self.devs {
            if s.is_some_and(|d| !d.paired && d.id != NO_ID) {
                *s = None;
            }
        }
        self.pairing = None;
    }

    /// Paired device `i`'s keys open under its row (previews).
    #[cfg(not(target_os = "none"))]
    pub fn open_dev(&mut self, i: u8) {
        self.dev_open = Some(i);
    }

    /// A question for the radios, queued for the shell.
    fn ask(&mut self, a: radio::Ask) {
        if let Some(s) = self.asks.iter_mut().find(|s| s.is_none()) {
            *s = Some(a);
            // (What the radio is told; what it answers is marked in
            // `radio_note`.)
            use radio::Ask as A;
            match a {
                A::Power(_) => did::did(did::w(24)),
                A::WifiPower(_) => did::did(did::w(1)),
                A::WifiScan => did::did(did::w(4)),
                A::WifiForget { .. } => did::did(did::w(7)),
                A::WifiSave { hidden, .. } => {
                    did::did(did::b(6));
                    if hidden {
                        did::did(did::w(8));
                    }
                }
                A::WifiAddress { set, .. } if set.by_hand => {
                    did::did(did::w(12));
                    did::did(did::w(13));
                }
                A::WifiRenew => did::did(did::w(19)),
                A::WifiDoze(_) => did::did(did::w(21)),
                A::Rename { .. } => did::did(did::w(27)),
                A::Services { .. } => did::did(did::w(30)),
                A::Forget(_) => did::did(did::w(29)),
                A::TestSound => did::did(did::b(3)),
                _ => {}
            }
        }
    }

    /// A headset paired by one tap connected once its bond's number (from
    /// 0x80) reaches its row.
    fn connect_paired(&mut self, id: u8) {
        let Some(row) = self.connect_after else {
            return;
        };
        let Some(d) = self.devs[usize::from(row)] else {
            self.connect_after = None;
            return;
        };
        if d.id != id || id < 0x80 || !d.paired {
            return;
        }
        self.connect_after = None;
        if d.connected {
            self.connecting = None;
        } else {
            self.connecting = Some(id);
            self.ask(radio::Ask::Connect(id));
        }
    }

    /// Opened by the OS: what it keeps for the app's rows asked for (power
    /// save; the radios' state comes with [`Wireless::new`]).
    pub fn opened(&mut self) {
        self.ask(radio::Ask::WifiDoze(None));
        // R942 (2026-12-21: joined at start-up): the joined network's
        // strength asked every opening, not only with Details (the
        // start-up's word came before the app)
        self.ask(radio::Ask::WifiInfo);
    }

    /// Whether a search is under way.
    #[must_use]
    pub fn searching(&self) -> bool {
        self.searching
    }

    /// The radios' word, as the OS's radio service sends it.
    pub fn radio_note(&mut self, n: radio::Note) {
        {
            use radio::Note as N;
            match n {
                N::Radios { .. } => did::shown(did::w(1)),
                N::Found { paired, .. } => did::shown(if paired { did::w(28) } else { did::w(26) }),
                N::Paired => did::did(did::w(26)),
                N::Forgot => did::did(did::w(29)),
                N::Net { .. } => {
                    did::shown(did::w(2));
                    did::shown(did::b(2));
                    did::shown(did::w(9));
                }
                N::WifiJoined { .. } => did::did(if self.trying.is_some() {
                    did::w(5)
                } else {
                    did::w(3)
                }),
                N::WifiLeft => {
                    did::did(did::w(6));
                    did::did(did::b(5));
                }
                N::WifiRefused(radio::WifiWhy::LowBattery) => did::did(did::w(22)),
                N::WifiInfo(_) => {
                    for r in [14, 15, 16, 18, 23] {
                        did::shown(did::w(r));
                    }
                }
                N::WifiPinged { done: true, .. } => did::did(did::w(20)),
                N::WifiChecked { .. } => {
                    did::did(did::b(4));
                    did::did(did::w(17));
                }
                _ => {}
            }
        }
        match n {
            radio::Note::Radios { wifi, bt } => {
                self.radios(wifi, bt);
                self.signal_kept();
            }
            radio::Note::Found {
                id,
                name,
                len,
                kind,
                paired,
                connected,
            } => {
                let kind = match kind {
                    radio::Kind::Keyboard => Kind::Keyboard,
                    radio::Kind::Mouse => Kind::Mouse,
                    radio::Kind::Controller => Kind::Controller,
                    radio::Kind::Headset => Kind::Headset,
                    radio::Kind::Other => Kind::Other,
                };
                // A device just paired, now under its bond's number: the
                // row the pairing was for takes it (os-0038: the row kept
                // the search's number, so FORGET asked forget 1, no such
                // bond, three times, and the bond's note, unnamed, matched
                // no row and came as a second
                // one)
                if paired && id != NO_ID {
                    let row = self.numbered.or(self.pairing.as_ref().map(|p| p.0));
                    if let Some(r) = row
                        && let Some(s) = self.devs.get_mut(usize::from(r)).and_then(Option::as_mut)
                        && s.id != id
                        && s.kind == kind
                    {
                        let old = s.id;
                        (s.id, s.paired) = (id, true);
                        self.numbered = None;
                        // 2026-12-21 (kit 91a5e181, the controller twice
                        // again): paired afresh over its own bond, the bond's
                        // row from start-up holds the same number; the row
                        // the pairing was for is the one kept
                        for (j, o) in self.devs.iter_mut().enumerate() {
                            if j != usize::from(r) && o.is_some_and(|o| o.paired && o.id == id) {
                                *o = None;
                            }
                        }
                        if self.connecting == Some(old) {
                            self.connecting = Some(id);
                        }
                        if self.test_owed == Some(old) {
                            self.test_owed = Some(id);
                        }
                    }
                }
                let shown = &name[..usize::from(len).min(32)];
                let mut d = Dev::new(shown, kind, paired, connected, None);
                d.id = id;
                // the OS's word on a connection asked: it ran, or it ended
                if self.connecting == Some(id) {
                    self.connecting = None;
                }
                // TEST asked before it connected: the chime now, or nothing
                // if the connection didn't come
                if self.test_owed == Some(id) && paired {
                    self.test_owed = None;
                    if connected {
                        self.ask(radio::Ask::TestSound);
                    }
                }
                self.found(d);
                if paired && connected && matches!(kind, Kind::Headset) {
                    did::did(did::w(32));
                }
                self.connect_paired(id);
            }
            radio::Note::Services { id, off } => {
                if let Some(d) = self
                    .devs
                    .iter_mut()
                    .flatten()
                    .find(|d| d.paired && d.id == id)
                {
                    d.off = off;
                }
            }
            radio::Note::SearchDone => {
                if self.searching {
                    let n = self.devs.iter().flatten().filter(|d| !d.paired).count();
                    self.found_last = Some(n as u8);
                }
                self.searching = false;
            }
            // a device forgotten: the paired rows go; the ones left come
            // again, numbered afresh
            radio::Note::Forgot => {
                // forgotten to be paired afresh, mostly: looked for at once,
                // so its PAIR is there (R804), unless something else is
                // connected (a search takes the radio off its sound)
                let gone = self.forgetting.take();
                let busy = self
                    .devs
                    .iter()
                    .flatten()
                    .any(|d| d.connected && Some(d.id) != gone);
                self.connecting = None;
                for s in &mut self.devs {
                    if s.is_some_and(|d| d.paired && d.id != NO_ID) {
                        *s = None;
                    }
                }
                self.dev_open = None;
                if gone.is_some() && self.bt && !busy && !self.searching {
                    self.search();
                }
            }
            radio::Note::Random(b) => self.random(b),
            radio::Note::Paired => self.pair_result(PairResult::Paired),
            radio::Note::WrongPin => self.pair_result(PairResult::WrongPin),
            radio::Note::TimedOut => self.pair_result(PairResult::TimedOut),
            radio::Note::Net {
                name,
                len,
                dbm,
                lock,
                b_joins,
                saved,
            } => {
                let security = match lock {
                    radio::Lock::Open => Security::Open,
                    radio::Lock::Wep => Security::Wep,
                    radio::Lock::Wpa => Security::Wpa,
                    radio::Lock::Wpa2 => Security::Wpa2,
                    radio::Lock::Wpa3 => Security::Wpa3,
                    radio::Lock::Other => Security::Other,
                };
                let mut net = Net::new(
                    &name[..usize::from(len).min(32)],
                    bars_of(i16::from(dbm)),
                    security,
                    Fit::judge(security, b_joins),
                );
                net.saved = saved;
                self.heard(net);
            }
            radio::Note::ScanDone => self.scanning = false,
            radio::Note::WifiJoined { name, len, addr } => {
                let name = &name[..usize::from(len).min(32)];
                // a network joined before the scan named it
                if !self.nets().any(|n| n.name() == name) {
                    let mut n = Net::new(name, 0, Security::Wpa2, Fit::Joins);
                    n.saved = true;
                    self.heard(n);
                }
                self.joined(name, self.minute);
                self.addr = Some(addr);
                self.scanning = false;
                self.left = None;
                self.check = Check::Idle;
                self.trying = None;
                self.refused = None;
            }
            radio::Note::WifiRefused(why) => {
                self.refused = Some(why);
                self.scanning = false;
                // the battery holds the radio off: the switch goes back
                if why == radio::WifiWhy::LowBattery {
                    self.wifi = false;
                    self.wifi_going = None;
                    self.trying = None;
                }
                // the network the password was for: not saved after all
                if let Some(t) = self.trying.or(self.left)
                    && why == radio::WifiWhy::WrongPassword
                {
                    self.left = None;
                    self.trying = Some(t);
                }
            }
            radio::Note::WifiLeft => {
                self.joined(b"", 0);
                self.addr = None;
                self.check = Check::Idle;
                self.info = None;
                self.details = false;
            }
            radio::Note::WifiInfo(i) => {
                // the joined network's bars follow its level now, not the
                // last scan's (R635)
                if i.dbm != 0
                    && let Some(n) = self.nets.iter_mut().flatten().find(|n| n.joined)
                {
                    n.bars = bars_of(i16::from(i.dbm));
                }
                self.info = Some(i);
            }
            radio::Note::WifiDoze(d) => self.doze = d,
            radio::Note::WifiAddress(set) => {
                if let Some(a) = self.addressing.as_mut() {
                    a.fill(set);
                    a.at = if a.by_hand { 0 } else { 3 };
                }
            }
            radio::Note::WifiPinged { replies, done } => {
                if let Some(p) = self.pinging.as_mut() {
                    p.replies = Some(replies);
                    p.done = done;
                }
            }
            radio::Note::WifiChecked {
                router,
                lookup,
                internet,
            } => self.check = Check::Done([router, lookup, internet]),
            radio::Note::FileOffered {
                from,
                from_len,
                name,
                name_len,
                len,
            } => {
                let from = &from[..usize::from(from_len).min(32)];
                let name = &name[..usize::from(name_len).min(radio::FILE_NAME)];
                self.file_offered(from, name, len);
            }
            radio::Note::FileDone { kept } => self.file_done(kept),
            radio::Note::BtSignal { percent } => self.signal = Some(percent.min(100)),
        }
    }

    fn pairing_over(&self) -> bool {
        self.pairing
            .is_some_and(|(_, f)| matches!(f.stage(), pair::Stage::Paired | pair::Stage::Failed(_)))
    }

    /// Text at list row `y` (the baseline), when it is on the screen.
    fn line(f: &mut Frame, x: u16, y: i32, font: &'static rp_app::Font, c: Argb, s: &[u8]) {
        if let Ok(sy) = u16::try_from(y) {
            f.text(x, sy, font, c, s);
        }
    }

    /// The pairing page: the device and where it is, the body by stage,
    /// then its keys. The next row's top.
    fn pair_part(&mut self, f: &mut Frame, cx: &Ctx, mut y: i32) -> i32 {
        use pair::{Stage, Why};
        let Some((i, flow)) = self.pairing else {
            return y;
        };
        let Some(dev) = self.devs[usize::from(i)] else {
            return y;
        };
        self.head(f, cx, y, b"PAIRING");
        y += 24;
        let card = self.card(f, cx, y, 1);
        let mut s = [0u8; 64];
        let note: &[u8] = match flow.stage() {
            Stage::Notice => b"Read this first",
            Stage::Typing => b"Type this on the keyboard, then Enter",
            Stage::Trying(k) => {
                let n = join(
                    &mut s,
                    &[
                        b"Trying the PIN it most likely has, ",
                        &[b'1' + k],
                        b" of 4",
                    ],
                );
                &s[..n]
            }
            Stage::AskPin => b"Type the PIN from its manual",
            Stage::Paired => b"Paired: it connects by itself when on",
            Stage::Failed(Why::NotOffered) => b"Can't pair: no use for it here yet",
            Stage::Failed(Why::Cancelled) => b"Not paired: cancelled",
            Stage::Failed(Why::TimedOut) => b"Not paired: it stopped answering",
            Stage::Failed(Why::WrongPin) => b"Not paired: the PIN didn't match",
        };
        if let Some(r) = card.and_then(|c| c.row(0)) {
            kit::row_words(f, cx, r, 0, dev.name(), note, b"", DIM);
        }
        y += i32::from(kit::ROW + 8) + 10;
        let inner = WIDE - 24;
        let x = MARGIN + 12;
        let big = cx.fonts.num;
        match flow.stage() {
            // the notice, kept up while a headset's or mouse's fixed PINs
            // are tried (R725: no tap to get past it; its PIN digits meant
            // nothing to the user)
            Stage::Notice | Stage::Trying(_) => {
                let rows = kit::wrap(cx.fonts.ui, pair::NOTICE.as_bytes(), inner, &mut |_| {});
                let h = rows * 24 + 20;
                let _ = kit::panel_at(f, cx, MARGIN, y, WIDE, h);
                let mut ly = y + 30;
                kit::wrap(cx.fonts.ui, pair::NOTICE.as_bytes(), inner, &mut |l| {
                    Self::line(f, x, ly, cx.fonts.ui, kit::TEXT, l);
                    ly += 24;
                });
                y += i32::from(h) + 10;
            }
            Stage::Typing => {
                // The groups laid out with drawn gaps (the numerals' font
                // has no space): one line when they fit, else two of two.
                let groups = flow.groups();
                let groups: &[&[u8]] = match groups.iter().position(|g| g.is_empty()) {
                    Some(k) => &groups[..k],
                    None => &groups,
                };
                let gap = 18;
                let width = |gs: &[&[u8]]| {
                    gs.iter().map(|g| big.width(g)).sum::<u16>()
                        + gap * gs.len().saturating_sub(1) as u16
                };
                let one = width(groups) <= inner;
                let h: u16 = if one { 92 } else { 132 };
                let _ = kit::panel_at(f, cx, MARGIN, y, WIDE, h);
                let r = Rect::new(MARGIN, 0, WIDE, 0);
                let mut by = y + 48;
                let line = |f: &mut Frame, gs: &[&[u8]], by: i32| {
                    let Ok(sy) = u16::try_from(by) else { return };
                    let mut gx = MARGIN + WIDE.saturating_sub(width(gs)) / 2;
                    for g in gs {
                        f.text(gx, sy, big, kit::TEXT, g);
                        gx += big.width(g) + gap;
                    }
                };
                if one {
                    line(f, groups, by);
                } else {
                    let half = groups.len().div_ceil(2);
                    line(f, &groups[..half], by);
                    by += 40;
                    line(f, &groups[half..], by);
                }
                let tip: &[u8] = if flow.stage() == Stage::Typing {
                    b"A new PIN on every try; nobody else needs it"
                } else {
                    b"Headphones and mice come with a fixed PIN"
                };
                if let Ok(sy) = u16::try_from(by + 30) {
                    kit::centred(f, r, sy, cx.fonts.label, DIM, tip);
                }
                y += i32::from(h) + 10;
            }
            Stage::AskPin => {
                let h = 64;
                let _ = kit::panel_at(f, cx, MARGIN, y, WIDE, h);
                let r = Rect::new(MARGIN, 0, WIDE, 0);
                if let Ok(sy) = u16::try_from(y + 46) {
                    if flow.pin().is_empty() {
                        kit::centred(
                            f,
                            r,
                            sy - 8,
                            cx.fonts.label,
                            DIM,
                            b"ITS PIN: 1 TO 16 DIGITS",
                        );
                    } else {
                        kit::centred(f, r, sy, big, kit::TEXT, flow.pin());
                    }
                }
                y += i32::from(h) + 10;
                let w = (WIDE - 2 * PAD_GAP) / 3;
                for (k, label) in PAD.iter().enumerate() {
                    let (col, row) = ((k % 3) as u16, (k / 3) as u16);
                    let kx = MARGIN + col * (w + PAD_GAP);
                    let ky = y + i32::from(row * (PAD_H + PAD_GAP));
                    let key = if *label == b"DEL" {
                        PairKey::Erase
                    } else {
                        PairKey::Digit(label[0])
                    };
                    self.gel_key(
                        f,
                        cx,
                        Rect::new(kx, 0, w, PAD_H),
                        ky,
                        label,
                        false,
                        Hit::PairKey(key),
                    );
                }
                y += i32::from(4 * (PAD_H + PAD_GAP)) + 4;
            }
            Stage::Paired | Stage::Failed(_) => {}
        }
        // The keys: the safe one on the left, the step on the right.
        let keys: [Option<(&[u8], PairKey, bool)>; 2] = match flow.stage() {
            Stage::Notice => [
                Some((b"CANCEL", PairKey::Cancel, false)),
                Some((b"CONTINUE", PairKey::Continue, true)),
            ],
            Stage::Typing | Stage::Trying(_) => [Some((b"CANCEL", PairKey::Cancel, false)), None],
            Stage::AskPin => [
                Some((b"CANCEL", PairKey::Cancel, false)),
                Some((b"PAIR", PairKey::Send, flow.ready())),
            ],
            Stage::Failed(Why::WrongPin) if dev.kind == Kind::Keyboard => [
                Some((b"DONE", PairKey::Done, false)),
                Some((b"TRY AGAIN", PairKey::Again, true)),
            ],
            Stage::Paired | Stage::Failed(_) => [None, Some((b"DONE", PairKey::Done, true))],
        };
        // A key on its own spans the row (as wide as the panel above it):
        // half a row with a hole beside it read as a key missing.
        let alone = keys.iter().flatten().count() == 1;
        let w = if alone { WIDE } else { (WIDE - PAD_GAP) / 2 };
        for (k, key) in keys.iter().enumerate() {
            if let Some((word, pk, on)) = *key {
                let kx = if alone {
                    MARGIN
                } else {
                    MARGIN + k as u16 * (w + PAD_GAP)
                };
                self.gel_key(
                    f,
                    cx,
                    Rect::new(kx, 0, w, 44),
                    y,
                    word,
                    on,
                    Hit::PairKey(pk),
                );
            }
        }
        y + 44 + 10
    }

    /// A gel key at list row `y` (`r`'s `y` ignored), a target for the
    /// stylus and the D-pad.
    #[allow(clippy::too_many_arguments)]
    fn gel_key(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, y: i32, word: &[u8], on: bool, h: Hit) {
        if self.list.shows(self.view(), y, i32::from(r.h))
            && let Ok(sy) = u16::try_from(y)
        {
            kit::gel(f, cx, Rect::new(r.x, sy, r.w, r.h), word, on);
        }
        self.target(h, Rect::new(r.x, 0, r.w, r.h), y);
    }
}

/// The radio's word on a pairing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PairResult {
    /// Paired and bonded.
    Paired,
    /// The PIN was refused.
    WrongPin,
    /// The device stopped answering.
    TimedOut,
}

mod hero;
mod offer;
pub mod pair;
pub use hero::Hero;
pub use offer::{FileKey, Look as OfferLook};

#[cfg(test)]
mod tests;
