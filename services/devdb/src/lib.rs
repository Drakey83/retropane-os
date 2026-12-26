//! Device databases inside the OS (ADR-0033; the owner, 2026-12-10: "i
//! want a database to be in the plans"; 2026-12-25: "everything needs to be
//! able to fit in rom").
//!
//! - **Controllers** ([`find_pad`]): SDL's controller database (zlib
//!   licence, credited in About), keyed by the controller's vendor and
//!   product ID (Bluetooth's Device ID record, USB's descriptor). Each
//!   says which of the device's own buttons, axes and hat makes each
//!   standard control ([`Target`]), in the numbering of the database's
//!   Windows rows (DirectInput's: buttons in usage order, axes X, Y, Z,
//!   Rx, Ry, Rz, slider, dial as present), which is exactly what `rp-hid`
//!   reads from the report descriptor.
//! - **Quirks** ([`quirks`]): Android's Bluetooth interop database (Apache
//!   2.0, credited in About): devices needing a workaround, by address
//!   prefix, name prefix, vendor and product, or maker, each with the
//!   workarounds ([`quirk`]) that mean something on this radio.
//!
//! And two of our own for USB ([`usb`]): devices needing another way in,
//! and what each country's keyboards type.
//!
//! Rule 0. SDL keeps its database as text parsed at start (hundreds of KB
//! in memory); Android parses its list into memory at Bluetooth's start; a
//! compressor (deflate) makes SDL's 87 KB of records 13.3 KB but needs them
//! unpacked to be read. Ours is packed once on the PC by what the data is:
//! most controllers are one of a few layouts with a control or two moved,
//! so each keeps only what differs, products sit under their vendor, and
//! the names (the device says its own) are left out. It is smaller than
//! deflate's, and a lookup walks it where it lies in the image: nothing
//! unpacked, no RAM, no card. The bytes are checked at the build (the
//! tests walk every table to its last byte); read as they are here, a
//! damaged one ends a lookup early and is never followed out of bounds.

#![cfg_attr(not(any(test, feature = "pack")), no_std)]
#![forbid(unsafe_code)]

use rp_hid::{AXES, Axes, HAT_NONE, State};

// The packer under the crate's own tests too: they check it, and a test
// run without xtask in the workspace (GitHub's coverage job) has no "pack".
#[cfg(any(test, feature = "pack"))]
pub mod pack;
pub mod usb;

/// SDL's controllers, packed ([`find_pad_in`]'s form).
pub static PADS: &[u8] = include_bytes!("../data/pads.bin");
/// Android's quirks, packed ([`quirks_in`]'s form).
pub static QUIRKS: &[u8] = include_bytes!("../data/quirks.bin");

/// A table read front to back; `None` past its end.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walk<'a>(pub &'a [u8]);

impl<'a> Walk<'a> {
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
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

/// Where a control comes from, in a byte: 0 none; a hat direction (`0x01` to
/// `0x3F`: the hat in bits 4-5, the direction's mask in 0-3: 1 up, 2 right,
/// 4 down, 8 left); a button (`0x40 | n`); an axis (`0x80 | flags | n`).
pub mod source {
    /// Nothing.
    pub const NONE: u8 = 0;
    /// A hat direction.
    pub const HAT: u8 = 0;
    /// Button `n` (0-31).
    pub const BUTTON: u8 = 0x40;
    /// Axis `n` (low nibble).
    pub const AXIS: u8 = 0x80;
    /// The axis read inverted (`~`).
    pub const INVERT: u8 = 0x10;
    /// Only the axis's upper half (`+a`).
    pub const PLUS: u8 = 0x20;
    /// Only the axis's lower half (`-a`).
    pub const MINUS: u8 = 0x40;
}

/// One controller's map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pad {
    /// Its vendor ID.
    pub vendor: u16,
    /// Its product ID.
    pub product: u16,
    /// Where each target comes from ([`source`]).
    pub map: [u8; 27],
}

impl Pad {
    /// The layout an unlisted controller gets: most HID gamepads' order
    /// (four face buttons, shoulders, the triggers' buttons, back, start,
    /// the sticks pressed; sticks X Y and Z Rz; the hat the D-pad).
    #[must_use]
    pub const fn standard() -> Self {
        use source::{AXIS, BUTTON, HAT};
        let mut map = [source::NONE; 27];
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
        Self {
            vendor: 0,
            product: 0,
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
                g.axes[t] =
                    if t >= 4 && m & source::AXIS != 0 && m & (source::PLUS | source::MINUS) == 0 {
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
fn nth_axis(axes: &Axes, n: u8) -> Option<usize> {
    (0..AXES)
        .filter(|i| axes.present & (1 << i) != 0)
        .nth(usize::from(n))
}

/// A source's value: buttons 0 or 32767, axes -32768..32767 (a half
/// axis 0..32767).
fn read_source(m: u8, axes: &Axes, s: &State) -> i32 {
    if m & source::AXIS != 0 {
        let Some(i) = nth_axis(axes, m & 0xF) else {
            return 0;
        };
        let mut v = scale(s.axes[i], axes.min[i], axes.max[i]);
        if m & source::INVERT != 0 {
            v = -1 - v;
        }
        return if m & source::PLUS != 0 {
            v.max(0)
        } else if m & source::MINUS != 0 {
            (-1 - v).max(0)
        } else {
            v
        };
    }
    const MASKS: [u8; 8] = [1, 3, 2, 6, 4, 12, 8, 9];
    let on = if m & source::BUTTON != 0 {
        s.buttons & (1 << (m & 31)) != 0
    } else {
        // the first hat only: rp-hid reads one
        m >> 4 == 0 && s.hat != HAT_NONE && MASKS[usize::from(s.hat & 7)] & m != 0
    };
    if on { 32_767 } else { 0 }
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

/// The controller with `vendor` and `product`, if SDL's list or ours has it.
#[must_use]
pub fn find_pad(vendor: u16, product: u16) -> Option<Pad> {
    find_pad_in(PADS, vendor, product)
}

/// [`find_pad`] in the table `t`: how many base layouts, each 27 sources;
/// how many vendors, each its ID, how many products, and each product's ID
/// and layout number (one byte below 128, else two, the high bits first
/// with bit 7 set); then the layouts in order, the commonest first: a word
/// whose low 27 bits mark the controls that differ from the base its top 5
/// name, then those controls' sources.
#[must_use]
#[inline(never)]
pub fn find_pad_in(t: &[u8], vendor: u16, product: u16) -> Option<Pad> {
    let mut w = Walk(t);
    let n = w.u8()?;
    let bases = w.take(usize::from(n) * 27)?;
    let mut at = None;
    for _ in 0..w.u8()? {
        let v = w.u16()?;
        for _ in 0..w.u8()? {
            let p = w.u16()?;
            let mut i = u16::from(w.u8()?);
            if i & 0x80 != 0 {
                i = (i & 0x7F) << 8 | u16::from(w.u8()?);
            }
            if (v, p) == (vendor, product) {
                at = Some(i);
            }
        }
    }
    fn layout<'a>(w: &mut Walk<'a>) -> Option<(u32, &'a [u8])> {
        let b = w.take(4)?;
        let mark = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let own = w.take((mark & 0x07FF_FFFF).count_ones() as usize)?;
        Some((mark, own))
    }
    for _ in 0..at? {
        layout(&mut w)?;
    }
    let (mark, own) = layout(&mut w)?;
    let base = (mark >> 27) as usize * 27;
    let mut map: [u8; 27] = bases.get(base..base + 27)?.try_into().ok()?;
    let moved = map
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| mark >> i & 1 != 0);
    for ((_, m), &o) in moved.zip(own) {
        *m = o;
    }
    Some(Pad {
        vendor,
        product,
        map,
    })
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

/// The longest key packed (a name's bytes; the form takes 64).
pub const KEY: usize = 32;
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

/// The workarounds every record matching `d` asks for, together.
#[must_use]
pub fn quirks(d: &Known<'_>) -> u32 {
    quirks_in(QUIRKS, d)
}

/// [`quirks`] in the table `t`: how many different sets of workarounds,
/// each 3 bytes; then to the end, each record: how it names its devices
/// ([`by`], less one, in the top two bits) and its key's length less one,
/// the key, its set's number. Read through once: a name or an address
/// matches by its start, so no search finds every match.
#[must_use]
#[inline(never)]
pub fn quirks_in(t: &[u8], d: &Known<'_>) -> u32 {
    let mut w = Walk(t);
    let mut bits = 0;
    let Some(sets) = w.u8().and_then(|n| w.take(usize::from(n) * 3)) else {
        return 0;
    };
    let mut next = || {
        let h = w.u8()?;
        let key = w.take(usize::from(h & 0x3F) + 1)?;
        Some((h >> 6, key, usize::from(w.u8()?) * 3))
    };
    while let Some((how, key, set)) = next() {
        if matches(how + 1, key, d)
            && let Some(b) = sets.get(set..set + 3)
        {
            bits |= u32::from_le_bytes([b[0], b[1], b[2], 0]);
        }
    }
    bits
}

/// Whether a record naming devices `how` by `k` names device `d`.
fn matches(how: u8, k: &[u8], d: &Known<'_>) -> bool {
    match how {
        by::ADDRESS => d.addr.is_some_and(|a| a.starts_with(k)),
        by::NAME => d.name.is_some_and(|n| n.starts_with(k)),
        by::IDS => d
            .ids
            .is_some_and(|(v, p)| k == [(v >> 8) as u8, v as u8, (p >> 8) as u8, p as u8]),
        by::MAKER => d.maker.is_some_and(|m| k == m.to_be_bytes()),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
