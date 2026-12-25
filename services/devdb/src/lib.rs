//! Device databases on the card (ADR-0033; the owner, 2026-12-10: "i want
//! a database to be in the plans", then "work on both of these").
//!
//! Tables, each a sorted run of fixed-size records after a 12-byte
//! header, read a record at a time through a reader (a binary search
//! touches about ten records), so nothing is held in memory:
//!
//! - **Controllers** ([`KIND_PADS`]): SDL's controller database (zlib
//!   licence, credited in About), keyed by the controller's vendor and
//!   product ID (Bluetooth's Device ID record, USB's descriptor). Each
//!   record says which of the device's own buttons, axes and hat makes
//!   each standard control ([`Target`]), in the numbering of the
//!   database's Windows rows (DirectInput's: buttons in usage order, axes
//!   X, Y, Z, Rx, Ry, Rz, slider, dial as present), which is exactly what
//!   `rp-hid` reads from the report descriptor.
//! - **Quirks** ([`KIND_QUIRKS`]): Android's Bluetooth interop database
//!   (Apache 2.0, credited in About): devices needing a workaround, by
//!   address prefix, name prefix, vendor and product, or maker, each with
//!   the workarounds ([`quirk`]) that mean something on this radio.
//!
//! And two of our own for USB ([`usb`]): devices needing another way in,
//! and what each country's keyboards type.
//!
//! Rule 0. SDL keeps its database as text parsed at start (hundreds of KB
//! in memory); Android parses its list into memory at Bluetooth's start.
//! Ours is packed once on the PC into binary-searchable records on the
//! card: a pairing reads ~1 KB, the OS keeps none of it, and a newer list
//! is a file copied to the card, never a new OS. A file is checked whole
//! before any record is believed (magic, kind, record size, count against
//! its length): a damaged or foreign one is refused, never followed.

#![cfg_attr(not(any(test, feature = "pack")), no_std)]
#![forbid(unsafe_code)]

use rp_hid::{AXES, Axes, HAT_NONE, State};

// The packer under the crate's own tests too: they check it, and a test
// run without xtask in the workspace (GitHub's coverage job) has no "pack".
#[cfg(any(test, feature = "pack"))]
pub mod pack;
pub mod usb;

/// A table's first four bytes.
pub const MAGIC: &[u8; 4] = b"RPDB";
/// The format's version.
pub const VERSION: u8 = 1;
/// The header's length.
pub const HEADER: usize = 12;
/// A controllers table.
pub const KIND_PADS: u8 = 1;
/// A quirks table.
pub const KIND_QUIRKS: u8 = 2;
/// A USB device quirks table ([`usb`]).
pub const KIND_USB: u8 = 3;
/// A keyboard layouts table ([`usb`]).
pub const KIND_KEYS: u8 = 4;
/// The longest table taken (bytes): far past either list's size.
pub const MAX_TABLE: u32 = 4 << 20;

/// Reads `buf.len()` bytes at `offset` of the table; false if it can't.
pub type Reader<'a> = &'a mut dyn FnMut(u32, &mut [u8]) -> bool;

/// Why a table was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Not a table, another kind, or a header that disagrees with the
    /// table's length.
    Malformed,
    /// The reader failed.
    Read,
}

/// A checked table: its kind's records, `count` of them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Table {
    /// Records.
    pub count: u32,
    size: u32,
}

impl Table {
    /// The header of a table `len` bytes long checked: the magic, the
    /// version, `kind`, its record size `size`, and a count that fills
    /// the table exactly.
    pub fn open(read: Reader<'_>, len: u32, kind: u8, size: usize) -> Result<Self, Error> {
        let mut h = [0u8; HEADER];
        if !(HEADER as u32..=MAX_TABLE).contains(&len) {
            return Err(Error::Malformed);
        }
        if !read(0, &mut h) {
            return Err(Error::Read);
        }
        let rec = u16::from_le_bytes([h[6], h[7]]);
        let count = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
        let fits = u64::from(count) * u64::from(rec) + HEADER as u64 == u64::from(len);
        if &h[..4] != MAGIC || h[4] != VERSION || h[5] != kind || usize::from(rec) != size || !fits
        {
            return Err(Error::Malformed);
        }
        Ok(Self {
            count,
            size: u32::from(rec),
        })
    }

    fn at(&self, i: u32) -> u32 {
        HEADER as u32 + i * self.size
    }
}

// ---------------------------------------------------------------- pads

/// The standard controls, in SDL's names and its order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Target {
    /// The bottom face button (A, cross).
    A,
    /// The right face button (B, circle).
    B,
    /// The left face button (X, square).
    X,
    /// The top face button (Y, triangle).
    Y,
    /// Back, select, share.
    Back,
    /// The home button (PS, Xbox).
    Guide,
    /// Start, options.
    Start,
    /// The left stick pressed.
    LeftStick,
    /// The right stick pressed.
    RightStick,
    /// The left shoulder.
    LeftShoulder,
    /// The right shoulder.
    RightShoulder,
    /// D-pad up.
    DpUp,
    /// D-pad down.
    DpDown,
    /// D-pad left.
    DpLeft,
    /// D-pad right.
    DpRight,
    /// An extra button (share, capture, mute).
    Misc1,
    /// Back paddle 1.
    Paddle1,
    /// Back paddle 2.
    Paddle2,
    /// Back paddle 3.
    Paddle3,
    /// Back paddle 4.
    Paddle4,
    /// The touchpad pressed.
    Touchpad,
    /// The left stick across.
    LeftX,
    /// The left stick up and down.
    LeftY,
    /// The right stick across.
    RightX,
    /// The right stick up and down.
    RightY,
    /// The left trigger.
    LeftTrigger,
    /// The right trigger.
    RightTrigger,
}

/// Every target, in order.
pub const TARGETS: [Target; 27] = [
    Target::A,
    Target::B,
    Target::X,
    Target::Y,
    Target::Back,
    Target::Guide,
    Target::Start,
    Target::LeftStick,
    Target::RightStick,
    Target::LeftShoulder,
    Target::RightShoulder,
    Target::DpUp,
    Target::DpDown,
    Target::DpLeft,
    Target::DpRight,
    Target::Misc1,
    Target::Paddle1,
    Target::Paddle2,
    Target::Paddle3,
    Target::Paddle4,
    Target::Touchpad,
    Target::LeftX,
    Target::LeftY,
    Target::RightX,
    Target::RightY,
    Target::LeftTrigger,
    Target::RightTrigger,
];

/// The first axis target ([`Target::LeftX`]); those before are buttons.
pub const FIRST_AXIS: usize = Target::LeftX as usize;

impl Target {
    /// SDL's name for it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        NAMES[self as usize]
    }
}

/// SDL's names, in [`TARGETS`]' order.
pub const NAMES: [&str; 27] = [
    "a",
    "b",
    "x",
    "y",
    "back",
    "guide",
    "start",
    "leftstick",
    "rightstick",
    "leftshoulder",
    "rightshoulder",
    "dpup",
    "dpdown",
    "dpleft",
    "dpright",
    "misc1",
    "paddle1",
    "paddle2",
    "paddle3",
    "paddle4",
    "touchpad",
    "leftx",
    "lefty",
    "rightx",
    "righty",
    "lefttrigger",
    "righttrigger",
];

/// Where a control comes from: 0 none; a button (`0x4000 | n`), an axis
/// (`0x8000 | flags | n`) or a hat direction (`0xC000 | hat << 4 | mask`).
pub mod source {
    /// Nothing.
    pub const NONE: u16 = 0;
    /// Button `n` (low byte).
    pub const BUTTON: u16 = 0x4000;
    /// Axis `n` (low nibble).
    pub const AXIS: u16 = 0x8000;
    /// A hat direction (hat in bits 4-7, the direction's mask in 0-3:
    /// 1 up, 2 right, 4 down, 8 left).
    pub const HAT: u16 = 0xC000;
    /// The axis read inverted (`~`).
    pub const INVERT: u16 = 0x0100;
    /// Only the axis's upper half (`+a`).
    pub const PLUS: u16 = 0x0200;
    /// Only the axis's lower half (`-a`).
    pub const MINUS: u16 = 0x0400;
    /// The kind's bits.
    pub const KIND: u16 = 0xC000;
}

/// The longest name kept (bytes, UTF-8, zero-padded).
pub const NAME: usize = 40;
/// A controller record: vendor, product, name, 27 sources, 2 spare.
pub const PAD_RECORD: usize = 4 + NAME + 2 * TARGETS.len() + 2;

/// One controller's map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pad {
    /// Its vendor ID.
    pub vendor: u16,
    /// Its product ID.
    pub product: u16,
    name: [u8; NAME],
    /// Where each target comes from ([`source`]).
    pub map: [u16; 27],
}

impl Pad {
    /// The layout an unlisted controller gets: most HID gamepads' order
    /// (four face buttons, shoulders, the triggers' buttons, back, start,
    /// the sticks pressed; sticks X Y and Z Rz; the hat the D-pad).
    #[must_use]
    pub const fn standard() -> Self {
        use source::{AXIS, BUTTON, HAT};
        let mut map = [0u16; 27];
        map[Target::A as usize] = BUTTON;
        map[Target::B as usize] = BUTTON | 1;
        map[Target::X as usize] = BUTTON | 2;
        map[Target::Y as usize] = BUTTON | 3;
        map[Target::LeftShoulder as usize] = BUTTON | 4;
        map[Target::RightShoulder as usize] = BUTTON | 5;
        map[Target::Back as usize] = BUTTON | 8;
        map[Target::Start as usize] = BUTTON | 9;
        map[Target::LeftStick as usize] = BUTTON | 10;
        map[Target::RightStick as usize] = BUTTON | 11;
        map[Target::Guide as usize] = BUTTON | 12;
        map[Target::DpUp as usize] = HAT | 1;
        map[Target::DpRight as usize] = HAT | 2;
        map[Target::DpDown as usize] = HAT | 4;
        map[Target::DpLeft as usize] = HAT | 8;
        map[Target::LeftX as usize] = AXIS;
        map[Target::LeftY as usize] = AXIS | 1;
        map[Target::RightX as usize] = AXIS | 2;
        map[Target::RightY as usize] = AXIS | 3;
        let mut name = [0u8; NAME];
        let n = b"Standard layout";
        let mut i = 0;
        while i < n.len() {
            name[i] = n[i];
            i += 1;
        }
        Self {
            vendor: 0,
            product: 0,
            name,
            map,
        }
    }

    /// Its name (as the database gives it).
    #[must_use]
    pub fn name(&self) -> &str {
        let n = self.name.iter().position(|&b| b == 0).unwrap_or(NAME);
        // a name cut mid-character keeps its whole characters
        match core::str::from_utf8(&self.name[..n]) {
            Ok(s) => s,
            Err(e) => core::str::from_utf8(&self.name[..e.valid_up_to()]).unwrap_or(""),
        }
    }

    /// The record's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; PAD_RECORD] {
        let mut b = [0u8; PAD_RECORD];
        b[..2].copy_from_slice(&self.vendor.to_le_bytes());
        b[2..4].copy_from_slice(&self.product.to_le_bytes());
        b[4..4 + NAME].copy_from_slice(&self.name);
        for (i, m) in self.map.iter().enumerate() {
            b[4 + NAME + 2 * i..][..2].copy_from_slice(&m.to_le_bytes());
        }
        b
    }

    /// A record read back.
    #[must_use]
    pub fn from_bytes(b: &[u8; PAD_RECORD]) -> Self {
        let mut name = [0u8; NAME];
        name.copy_from_slice(&b[4..4 + NAME]);
        let mut map = [0u16; 27];
        for (i, m) in map.iter_mut().enumerate() {
            *m = u16::from_le_bytes([b[4 + NAME + 2 * i], b[5 + NAME + 2 * i]]);
        }
        Self {
            vendor: u16::from_le_bytes([b[0], b[1]]),
            product: u16::from_le_bytes([b[2], b[3]]),
            name,
            map,
        }
    }

    /// A record made on the PC.
    #[must_use]
    pub fn new(vendor: u16, product: u16, name: &str, map: [u16; 27]) -> Self {
        let mut n = [0u8; NAME];
        // whole characters only
        let mut end = name.len().min(NAME);
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        n[..end].copy_from_slice(&name.as_bytes()[..end]);
        Self {
            vendor,
            product,
            name: n,
            map,
        }
    }

    /// A report read by `rp-hid` as the standard controls.
    #[must_use]
    pub fn apply(&self, axes: &Axes, s: &State) -> Gamepad {
        let mut g = Gamepad::default();
        for (t, &m) in self.map.iter().enumerate() {
            let v = read_source(m, axes, s);
            if t < FIRST_AXIS {
                // a button pressed past a third of the way (an axis used
                // as a button, a trigger's half)
                if v > 32_767 / 3 {
                    g.buttons |= 1 << t;
                }
            } else {
                let t = t - FIRST_AXIS;
                // triggers run 0 to full; SDL maps a whole axis onto that
                g.axes[t] = if t >= 4
                    && m & (source::PLUS | source::MINUS) == 0
                    && m & source::KIND == source::AXIS
                {
                    ((v + 32_768) / 2) as i16
                } else {
                    v as i16
                };
            }
        }
        g
    }
}

/// An axis's value in -32768..32767 from its range.
fn scale(v: i32, min: i32, max: i32) -> i32 {
    if max <= min {
        return 0;
    }
    let span = i64::from(max) - i64::from(min);
    let x = (i64::from(v.clamp(min, max)) - i64::from(min)) * 65_535 / span - 32_768;
    x as i32
}

/// The axis numbered `n` among those present (DirectInput's numbering):
/// its slot in [`State::axes`].
fn nth_axis(axes: &Axes, n: u16) -> Option<usize> {
    (0..AXES)
        .filter(|i| axes.present & (1 << i) != 0)
        .nth(usize::from(n))
}

/// A source's value: buttons 0 or 32767, axes -32768..32767 (a half
/// axis 0..32767).
fn read_source(m: u16, axes: &Axes, s: &State) -> i32 {
    match m & source::KIND {
        source::BUTTON => {
            let n = m & 0xFF;
            if n < 32 && s.buttons & (1 << n) != 0 {
                32_767
            } else {
                0
            }
        }
        source::AXIS => {
            let Some(i) = nth_axis(axes, m & 0xF) else {
                return 0;
            };
            let mut v = scale(s.axes[i], axes.min[i], axes.max[i]);
            if m & source::INVERT != 0 {
                v = -1 - v;
            }
            if m & source::PLUS != 0 {
                v.max(0)
            } else if m & source::MINUS != 0 {
                (-1 - v).max(0)
            } else {
                v
            }
        }
        source::HAT => {
            // the first hat only: rp-hid reads one
            if (m >> 4) & 0xF != 0 || s.hat == HAT_NONE {
                return 0;
            }
            const MASKS: [u16; 8] = [1, 3, 2, 6, 4, 12, 8, 9];
            if MASKS[usize::from(s.hat & 7)] & m & 0xF != 0 {
                32_767
            } else {
                0
            }
        }
        _ => 0,
    }
}

/// A controller's state as the standard controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Gamepad {
    /// A bit for each button target held (bit [`Target`] as index).
    pub buttons: u32,
    /// The sticks (-32768..32767) and triggers (0..32767): left X, left
    /// Y, right X, right Y, left trigger, right trigger.
    pub axes: [i16; 6],
}

impl Gamepad {
    /// Whether `t` (a button target) is held.
    #[must_use]
    pub fn held(&self, t: Target) -> bool {
        (t as usize) < FIRST_AXIS && self.buttons & (1 << t as u32) != 0
    }
}

/// The controller with `vendor` and `product` in the table, if listed.
pub fn find_pad(
    read: Reader<'_>,
    len: u32,
    vendor: u16,
    product: u16,
) -> Result<Option<Pad>, Error> {
    let t = Table::open(read, len, KIND_PADS, PAD_RECORD)?;
    let want = u32::from(vendor) << 16 | u32::from(product);
    let (mut lo, mut hi) = (0u32, t.count);
    let mut b = [0u8; PAD_RECORD];
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if !read(t.at(mid), &mut b) {
            return Err(Error::Read);
        }
        let p = Pad::from_bytes(&b);
        let key = u32::from(p.vendor) << 16 | u32::from(p.product);
        match key.cmp(&want) {
            core::cmp::Ordering::Equal => return Ok(Some(p)),
            core::cmp::Ordering::Less => lo = mid + 1,
            core::cmp::Ordering::Greater => hi = mid,
        }
    }
    Ok(None)
}

// -------------------------------------------------------------- quirks

/// The workarounds that mean something on this host (a Bluetooth 1.2
/// radio, classic links only); Android's Low Energy ones are dropped
/// when packed.
pub mod quirk {
    /// Never ask for a role switch, nor allow one.
    pub const NO_ROLE_SWITCH: u32 = 1 << 0;
    /// No sniff mode.
    pub const NO_SNIFF: u32 = 1 << 1;
    /// No sniff mode while a voice link is up.
    pub const NO_SNIFF_IN_CALL: u32 = 1 << 2;
    /// A keyboard that wants a fixed PIN, not one typed.
    pub const FIXED_PIN_KEYBOARD: u32 = 1 << 3;
    /// Don't try the usual fixed PINs: ask the user.
    pub const NO_AUTO_PAIRING: u32 = 1 << 4;
    /// Pair again once if the first try fails.
    pub const RETRY_PAIRING: u32 = 1 << 5;
    /// No absolute volume (AVRCP): the level set here only.
    pub const NO_ABSOLUTE_VOLUME: u32 = 1 << 6;
    /// Never reconfigure an AVDTP stream: close and open it again.
    pub const NO_AVDTP_RECONFIGURE: u32 = 1 << 7;
    /// Don't ask its name.
    pub const NO_NAME_REQUEST: u32 = 1 << 8;
    /// No HFP indicators (`AT+BIND`).
    pub const NO_HF_INDICATORS: u32 = 1 << 9;
    /// No HFP codec negotiation (CVSD only).
    pub const NO_CODEC_NEGOTIATION: u32 = 1 << 10;
    /// A voice link it refuses: try once more.
    pub const RETRY_SCO: u32 = 1 << 11;
    /// A mouse that pairs without authentication.
    pub const NO_AUTH_POINTING: u32 = 1 << 12;
    /// AVRCP 1.3 at most.
    pub const AVRCP_13: u32 = 1 << 13;
    /// AVRCP 1.4 at most.
    pub const AVRCP_14: u32 = 1 << 14;
    /// Reconnecting music: no SDP first.
    pub const A2DP_NO_SDP_ON_RECONNECT: u32 = 1 << 15;
    /// A HID device's sniff interval kept short.
    pub const HID_SHORT_SNIFF: u32 = 1 << 16;
    /// Skip HFP's `AT+BIND`.
    pub const SLC_NO_BIND: u32 = 1 << 17;
    /// Don't use its hands-free profile.
    pub const NO_HANDS_FREE: u32 = 1 << 18;
    /// Wait longer for its hands-free connection.
    pub const SLOW_HFP_CONNECT: u32 = 1 << 19;
    /// Don't connect again after a connection collision.
    pub const NO_RECONNECT_AFTER_COLLISION: u32 = 1 << 20;
    /// No AVRCP player application settings.
    pub const NO_PLAYER_SETTINGS: u32 = 1 << 21;
    /// Its HID vendor and product IDs read wrongly: the database's used.
    pub const HID_ID_FIXED: u32 = 1 << 22;
    /// A voice link set up only after a pause.
    pub const DELAY_SCO: u32 = 1 << 23;

    /// Each bit's name, for logs.
    pub const NAMES: [&str; 24] = [
        "no role switch",
        "no sniff",
        "no sniff in a call",
        "fixed PIN keyboard",
        "no automatic pairing",
        "retry pairing",
        "no absolute volume",
        "no AVDTP reconfigure",
        "no name request",
        "no HF indicators",
        "no codec negotiation",
        "retry SCO",
        "no authentication for pointing",
        "AVRCP 1.3",
        "AVRCP 1.4",
        "no SDP on reconnect",
        "short HID sniff",
        "no AT+BIND",
        "no hands-free",
        "slow hands-free connect",
        "no reconnect after collision",
        "no player settings",
        "HID IDs fixed",
        "delay SCO",
    ];
}

/// How a quirk record names its devices.
pub mod by {
    /// The first 3 or 4 bytes of the address (most significant first).
    pub const ADDRESS: u8 = 1;
    /// A name the device's starts with.
    pub const NAME: u8 = 2;
    /// Vendor and product IDs (4 bytes, big-endian).
    pub const IDS: u8 = 3;
    /// The radio's maker (2 bytes, big-endian, from Read Remote Version).
    pub const MAKER: u8 = 4;
}

/// The longest key kept (a name's bytes).
pub const KEY: usize = 32;
/// A quirk record: how, the key's length, the key, the quirks' bits.
pub const QUIRK_RECORD: usize = 2 + KEY + 4;

/// One quirk record.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Quirk {
    /// How it names devices ([`by`]).
    pub by: u8,
    len: u8,
    key: [u8; KEY],
    /// The workarounds ([`quirk`]).
    pub bits: u32,
}

impl Quirk {
    /// A record (a key longer than [`KEY`] cut).
    #[must_use]
    pub fn new(by: u8, key: &[u8], bits: u32) -> Self {
        let n = key.len().min(KEY);
        let mut k = [0u8; KEY];
        k[..n].copy_from_slice(&key[..n]);
        Self {
            by,
            len: n as u8,
            key: k,
            bits,
        }
    }

    /// Its key.
    #[must_use]
    pub fn key(&self) -> &[u8] {
        &self.key[..usize::from(self.len).min(KEY)]
    }

    /// The record's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; QUIRK_RECORD] {
        let mut b = [0u8; QUIRK_RECORD];
        b[0] = self.by;
        b[1] = self.len;
        b[2..2 + KEY].copy_from_slice(&self.key);
        b[2 + KEY..].copy_from_slice(&self.bits.to_le_bytes());
        b
    }

    /// A record read back.
    #[must_use]
    pub fn from_bytes(b: &[u8; QUIRK_RECORD]) -> Self {
        let mut key = [0u8; KEY];
        key.copy_from_slice(&b[2..2 + KEY]);
        Self {
            by: b[0],
            len: b[1].min(KEY as u8),
            key,
            bits: u32::from_le_bytes([b[2 + KEY], b[3 + KEY], b[4 + KEY], b[5 + KEY]]),
        }
    }
}

/// What a device is known by, for [`quirks`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Known<'a> {
    /// Its address, most significant byte first.
    pub addr: Option<[u8; 6]>,
    /// Its name.
    pub name: Option<&'a [u8]>,
    /// Its vendor and product IDs.
    pub ids: Option<(u16, u16)>,
    /// Its radio's maker.
    pub maker: Option<u16>,
}

/// The workarounds every record matching `d` asks for, together: the
/// table read through once (a name or address matches by its start, so
/// no single search finds every match; Android's list packs to ~480
/// records, ~18 KB, read once at pairing).
pub fn quirks(read: Reader<'_>, len: u32, d: &Known<'_>) -> Result<u32, Error> {
    let t = Table::open(read, len, KIND_QUIRKS, QUIRK_RECORD)?;
    let mut bits = 0;
    let mut b = [0u8; QUIRK_RECORD];
    for i in 0..t.count {
        if !read(t.at(i), &mut b) {
            return Err(Error::Read);
        }
        let q = Quirk::from_bytes(&b);
        let hit = matches(&q, d);
        if hit {
            bits |= q.bits;
        }
    }
    Ok(bits)
}

// ------------------------------------------------------------ streams

/// A table read as it streams by, for a file system that reads files only
/// front to back (the test images' FAT driver): the header checked before
/// any record is passed on, each record handed over in turn, the length
/// checked at the end ([`Scan::finish`]); nothing but one record held.
pub struct Scan<const R: usize> {
    kind: u8,
    head: [u8; HEADER],
    rec: [u8; R],
    at: u64,
    count: u32,
    seen: u32,
    bad: bool,
}

impl<const R: usize> Scan<R> {
    /// A scan of a table of `kind` with records of `R` bytes.
    #[must_use]
    pub const fn new(kind: u8) -> Self {
        Self {
            kind,
            head: [0; HEADER],
            rec: [0; R],
            at: 0,
            count: 0,
            seen: 0,
            bad: false,
        }
    }

    /// The next piece of the table; each whole record goes to `each`.
    pub fn feed(&mut self, piece: &[u8], each: &mut dyn FnMut(&[u8; R])) {
        for &b in piece {
            if self.bad {
                return;
            }
            if self.at < HEADER as u64 {
                self.head[self.at as usize] = b;
                self.at += 1;
                if self.at == HEADER as u64 {
                    let h = &self.head;
                    let rec = u16::from_le_bytes([h[6], h[7]]);
                    self.count = u32::from_le_bytes([h[8], h[9], h[10], h[11]]);
                    self.bad = &h[..4] != MAGIC
                        || h[4] != VERSION
                        || h[5] != self.kind
                        || usize::from(rec) != R
                        || u64::from(self.count) * R as u64 + HEADER as u64 > u64::from(MAX_TABLE);
                }
                continue;
            }
            let i = ((self.at - HEADER as u64) % R as u64) as usize;
            self.rec[i] = b;
            self.at += 1;
            if i == R - 1 {
                self.seen += 1;
                if self.seen > self.count {
                    self.bad = true;
                    return;
                }
                each(&self.rec);
            }
        }
    }

    /// The table's records, or why it's refused: not a table of this
    /// kind, or cut short, or longer than its header says.
    pub fn finish(&self) -> Result<u32, Error> {
        let whole = self.at == HEADER as u64 + u64::from(self.count) * R as u64;
        if self.bad || self.at < HEADER as u64 || !whole {
            return Err(Error::Malformed);
        }
        Ok(self.count)
    }
}

/// A table read front to back: each call hands every piece to the given
/// function in turn; false if the file couldn't be read.
pub type Stream<'a> = &'a mut dyn FnMut(&mut dyn FnMut(&[u8])) -> bool;

/// The controller with `vendor` and `product` in a table that `stream`
/// feeds piece by piece (false: the file couldn't be read).
pub fn find_pad_streamed(
    stream: Stream<'_>,
    vendor: u16,
    product: u16,
) -> Result<Option<Pad>, Error> {
    let mut scan = Scan::<PAD_RECORD>::new(KIND_PADS);
    let mut found = None;
    let ok = stream(&mut |piece| {
        scan.feed(piece, &mut |r| {
            let p = Pad::from_bytes(r);
            if found.is_none() && p.vendor == vendor && p.product == product {
                found = Some(p);
            }
        });
    });
    if !ok {
        return Err(Error::Read);
    }
    scan.finish()?;
    Ok(found)
}

/// [`quirks`] from a table that `stream` feeds piece by piece.
pub fn quirks_streamed(stream: Stream<'_>, d: &Known<'_>) -> Result<u32, Error> {
    let mut scan = Scan::<QUIRK_RECORD>::new(KIND_QUIRKS);
    let mut bits = 0;
    let ok = stream(&mut |piece| {
        scan.feed(piece, &mut |r| {
            if matches(&Quirk::from_bytes(r), d) {
                bits |= Quirk::from_bytes(r).bits;
            }
        });
    });
    if !ok {
        return Err(Error::Read);
    }
    scan.finish()?;
    Ok(bits)
}

/// Whether quirk record `q` names device `d`.
fn matches(q: &Quirk, d: &Known<'_>) -> bool {
    let k = q.key();
    match q.by {
        by::ADDRESS => d
            .addr
            .is_some_and(|a| !k.is_empty() && k.len() <= 6 && a.starts_with(k)),
        by::NAME => d.name.is_some_and(|n| !k.is_empty() && n.starts_with(k)),
        by::IDS => d
            .ids
            .is_some_and(|(v, p)| k == [(v >> 8) as u8, v as u8, (p >> 8) as u8, p as u8]),
        by::MAKER => d.maker.is_some_and(|m| k == m.to_be_bytes()),
        _ => false,
    }
}

/// A table's header for `count` records of `size` bytes.
#[must_use]
pub fn header(kind: u8, size: usize, count: u32) -> [u8; HEADER] {
    let mut h = [0u8; HEADER];
    h[..4].copy_from_slice(MAGIC);
    h[4] = VERSION;
    h[5] = kind;
    h[6..8].copy_from_slice(&(size as u16).to_le_bytes());
    h[8..].copy_from_slice(&count.to_le_bytes());
    h
}

#[cfg(test)]
mod tests;
