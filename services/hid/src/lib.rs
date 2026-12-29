//! HID's report descriptors and reports, for USB and Bluetooth alike
//! (ADR-0033 R1: one hardened parser for both transports). No allocation,
//! no unsafe, no I/O: a descriptor becomes a fixed table of the input
//! fields this OS uses, and a report becomes keys, buttons and motion.
//!
//! Rule 0. Windows' HID parser builds a collection tree with allocation
//! for every item; Linux's hid-core allocates per field and has a long
//! list of parser CVEs. Ours keeps at most [`FIELDS`] fields in a fixed
//! table, takes only input fields whose usages the OS acts on (keyboard
//! keys, buttons, X, Y, wheel, media keys), refuses long items and
//! nesting past [`DEPTH`], and bounds-checks every bit it reads against
//! the report: a hostile descriptor is refused, never followed. A
//! keyboard's ErrorRollOver report (too many keys at once) is passed over
//! rather than read as keys, and the boot protocols
//! ([`Layout::boot_keyboard`], [`Layout::boot_mouse`]) stand in when a
//! descriptor is refused, so a cheap keyboard still types.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

/// The most fields a layout keeps.
pub const FIELDS: usize = 64;
/// The deepest collection nesting taken.
pub const DEPTH: usize = 8;
/// The longest report (bytes, the report ID included) read.
pub const MAX_REPORT: usize = 64;

pub mod keymap;
pub mod lights;

/// Usage pages this OS acts on.
pub mod page {
    /// Generic desktop (X, Y, wheel).
    pub const DESKTOP: u16 = 0x01;
    /// Keyboard and keypad.
    pub const KEYS: u16 = 0x07;
    /// Buttons.
    pub const BUTTONS: u16 = 0x09;
    /// Consumer (media keys).
    pub const CONSUMER: u16 = 0x0C;
}

/// Why a descriptor was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// A long item, an item running past the bytes, nesting too deep, an
    /// unbalanced collection or a field too big.
    Malformed,
    /// More fields than [`FIELDS`].
    TooMany,
}

/// One input field: `count` values of `size` bits from bit `at` of the
/// report with ID `id` (0: reports carry no ID).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Field {
    /// The report's ID.
    pub id: u8,
    /// Its usage page.
    pub page: u16,
    /// The first usage (a variable field's own; an array's minimum).
    pub usage: u16,
    /// The last usage (equal to `usage` for one variable).
    pub usage_max: u16,
    /// The first bit, after the report ID's byte.
    pub at: u16,
    /// Bits a value.
    pub size: u8,
    /// Values.
    pub count: u8,
    /// An array (values are usages) rather than variables.
    pub array: bool,
    /// Relative (motion) rather than absolute.
    pub relative: bool,
    /// Values signed (logical minimum below 0).
    pub signed: bool,
    /// The logical minimum (an array's values count usages from it).
    pub min: i32,
    /// The logical maximum (an axis's far end, for its centre and scale).
    pub max: i32,
}

/// A device's input fields.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    fields: [Field; FIELDS],
    n: usize,
    /// Whether reports carry an ID byte.
    pub ids: bool,
}

#[derive(Clone, Copy, Default)]
struct Global {
    page: u16,
    size: u32,
    count: u32,
    id: u8,
    min: i32,
    max: i32,
}

fn sval(d: &[u8]) -> i32 {
    match *d {
        [a] => i32::from(a as i8),
        [a, b] => i32::from(i16::from_le_bytes([a, b])),
        [a, b, c, e] => i32::from_le_bytes([a, b, c, e]),
        _ => 0,
    }
}

fn uval(d: &[u8]) -> u32 {
    d.iter().rev().fold(0, |a, &x| a << 8 | u32::from(x))
}

impl Layout {
    /// No fields.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            fields: [Field {
                id: 0,
                page: 0,
                usage: 0,
                usage_max: 0,
                at: 0,
                size: 0,
                count: 0,
                array: false,
                relative: false,
                signed: false,
                min: 0,
                max: 0,
            }; FIELDS],
            n: 0,
            ids: false,
        }
    }

    /// The absolute axes this device sends ([`State::axes`]' slots) and
    /// their ranges.
    #[must_use]
    pub fn axes(&self) -> Axes {
        let mut a = Axes::default();
        for f in self
            .fields()
            .iter()
            .filter(|f| f.page == page::DESKTOP && !f.relative && !f.array)
        {
            for u in f.usage..=f.usage_max {
                if let Some(i) = axis_slot(u) {
                    a.present |= 1 << i;
                    a.min[i] = f.min;
                    a.max[i] = f.max;
                }
            }
        }
        a
    }

    /// The fields.
    #[must_use]
    pub fn fields(&self) -> &[Field] {
        &self.fields[..self.n]
    }

    fn push(&mut self, f: Field) -> Result<(), Error> {
        let slot = self.fields.get_mut(self.n).ok_or(Error::TooMany)?;
        *slot = f;
        self.n += 1;
        Ok(())
    }

    /// Reads a report descriptor.
    pub fn parse(desc: &[u8]) -> Result<Self, Error> {
        let mut l = Self::empty();
        l.parse_into(desc)?;
        Ok(l)
    }

    /// [`parse`](Self:parse) into this layout, in place: a caller keeping
    /// its layout in its own state builds no second copy on its stack (the
    /// layout and the parse's tables once made a 4 KiB frame, rp-bthid
    /// 2026-12-10). On an error the layout holds what was read so far.
    #[inline(never)]
    pub fn parse_into(&mut self, desc: &[u8]) -> Result<(), Error> {
        // cleared in place: fields past `n` are never read (a fresh
        // empty layout built here and copied in cost 1.8 KB of stack)
        self.n = 0;
        self.ids = false;
        let l = self;
        let mut g = Global::default();
        let mut stack = [Global::default(); 4];
        let mut sp = 0;
        let mut depth = 0usize;
        // Local usages: up to 16 listed, or a range.
        let mut usages = [0u16; 16];
        let mut nu = 0usize;
        let (mut umin, mut umax) = (None::<u16>, None::<u16>);
        // Bits so far in each report ID's input report (IDs 0-255), held
        // to u16: past MAX_REPORT's 512 bits a field is skipped anyway.
        let mut bits = [0u16; 256];
        let mut b = desc;
        while let Some((&h, rest)) = b.split_first() {
            if h == 0xFE {
                return Err(Error::Malformed);
            }
            let n = [0, 1, 2, 4][usize::from(h & 3)];
            let d = rest.get(..n).ok_or(Error::Malformed)?;
            b = &rest[n..];
            let (kind, tag) = ((h >> 2) & 3, h >> 4);
            match (kind, tag) {
                // Main items.
                (0, 0x8) => {
                    let flags = uval(d);
                    let total = g.size.saturating_mul(g.count);
                    let start = u32::from(bits[usize::from(g.id)]);
                    let end = start.saturating_add(total);
                    bits[usize::from(g.id)] = end.min(u32::from(u16::MAX)) as u16;
                    // A field past MAX_REPORT (or wider than 32 bits) is
                    // skipped, not the descriptor: a PS4 controller also
                    // describes 77-byte and longer reports (its motion and
                    // touchpad) beside the 10-byte one with its buttons
                    // (the X51v, bthid-0004, 2026-12-10).
                    if g.size > 32 || end > 8 * MAX_REPORT as u32 {
                        nu = 0;
                        (umin, umax) = (None, None);
                        continue;
                    }
                    let at = start as u16;
                    let constant = flags & 1 != 0;
                    let array = flags & 2 == 0;
                    let wanted = matches!(
                        g.page,
                        page::DESKTOP | page::KEYS | page::BUTTONS | page::CONSUMER
                    );
                    if !constant && wanted && g.size > 0 && g.count > 0 {
                        let base = Field {
                            id: g.id,
                            page: g.page,
                            at,
                            size: g.size as u8,
                            array,
                            relative: flags & 4 != 0,
                            signed: g.min < 0,
                            min: g.min,
                            max: g.max,
                            ..Field::default()
                        };
                        if array || umin.is_some() {
                            let lo = umin
                                .or(usages.first().copied().filter(|_| nu > 0))
                                .unwrap_or(0);
                            let hi = umax.unwrap_or(lo).max(lo);
                            l.push(Field {
                                usage: lo,
                                usage_max: hi,
                                count: g.count.min(255) as u8,
                                ..base
                            })?;
                        } else {
                            // Variables named one by one: a field each (the
                            // last usage repeats for the rest).
                            for i in 0..g.count {
                                let u = if nu == 0 {
                                    0
                                } else {
                                    usages[(i as usize).min(nu - 1)]
                                };
                                if u != 0 {
                                    l.push(Field {
                                        usage: u,
                                        usage_max: u,
                                        at: at + (i * g.size) as u16,
                                        count: 1,
                                        ..base
                                    })?;
                                }
                            }
                        }
                    }
                    nu = 0;
                    (umin, umax) = (None, None);
                }
                // Output and feature: their bits don't move the input's.
                (0, 0x9 | 0xB) => {
                    nu = 0;
                    (umin, umax) = (None, None);
                }
                (0, 0xA) => {
                    depth += 1;
                    if depth > DEPTH {
                        return Err(Error::Malformed);
                    }
                    nu = 0;
                    (umin, umax) = (None, None);
                }
                (0, 0xC) => depth = depth.checked_sub(1).ok_or(Error::Malformed)?,
                // Global items.
                (1, 0x0) => g.page = uval(d) as u16,
                (1, 0x1) => g.min = sval(d),
                // read signed only when the minimum is (0..255 in a byte
                // is 255, not -1)
                (1, 0x2) => g.max = if g.min < 0 { sval(d) } else { uval(d) as i32 },
                (1, 0x7) => g.size = uval(d),
                (1, 0x8) => {
                    let id = uval(d);
                    if id == 0 || id > 255 {
                        return Err(Error::Malformed);
                    }
                    g.id = id as u8;
                    l.ids = true;
                }
                (1, 0x9) => g.count = uval(d),
                (1, 0xA) => {
                    *stack.get_mut(sp).ok_or(Error::Malformed)? = g;
                    sp += 1;
                }
                (1, 0xB) => {
                    sp = sp.checked_sub(1).ok_or(Error::Malformed)?;
                    g = stack[sp];
                }
                // Local items: a usage with a page in its top half takes
                // its low 16 bits (the pages used here are all one page).
                (2, 0x0) => {
                    if nu < usages.len() {
                        usages[nu] = uval(d) as u16;
                        nu += 1;
                    }
                }
                (2, 0x1) => umin = Some(uval(d) as u16),
                (2, 0x2) => umax = Some(uval(d) as u16),
                _ => {}
            }
        }
        if depth != 0 {
            return Err(Error::Malformed);
        }
        Ok(())
    }

    /// The boot keyboard's report (modifiers, a reserved byte, six keys).
    #[must_use]
    pub fn boot_keyboard() -> Self {
        let mut l = Self::empty();
        let base = Field {
            page: page::KEYS,
            size: 1,
            count: 1,
            ..Field::default()
        };
        for i in 0..8u16 {
            let _ = l.push(Field {
                usage: 0xE0 + i,
                usage_max: 0xE0 + i,
                at: i,
                ..base
            });
        }
        let _ = l.push(Field {
            usage: 0,
            usage_max: 0xFF,
            at: 16,
            size: 8,
            count: 6,
            array: true,
            ..base
        });
        l
    }

    /// The boot mouse's report (three buttons, X, Y).
    #[must_use]
    pub fn boot_mouse() -> Self {
        let mut l = Self::empty();
        let b = Field {
            page: page::BUTTONS,
            size: 1,
            count: 1,
            ..Field::default()
        };
        for i in 0..3u16 {
            let _ = l.push(Field {
                usage: i + 1,
                usage_max: i + 1,
                at: i,
                ..b
            });
        }
        let m = Field {
            page: page::DESKTOP,
            size: 8,
            count: 1,
            relative: true,
            signed: true,
            ..Field::default()
        };
        let _ = l.push(Field {
            usage: 0x30,
            usage_max: 0x30,
            at: 8,
            ..m
        });
        let _ = l.push(Field {
            usage: 0x31,
            usage_max: 0x31,
            at: 16,
            ..m
        });
        l
    }
}

/// Bits `at..at + size` of `data` (little-endian, HID's order), `None`
/// past its end.
#[must_use]
pub fn bits(data: &[u8], at: u32, size: u8) -> Option<u32> {
    if size == 0 || size > 32 {
        return None;
    }
    let end = at.checked_add(u32::from(size))?;
    if end > 8 * data.len() as u32 {
        return None;
    }
    let mut v = 0u64;
    let (first, last) = (at / 8, (end - 1) / 8);
    for (k, i) in (first..=last).enumerate() {
        v |= u64::from(data[i as usize]) << (8 * k);
    }
    Some(((v >> (at % 8)) & ((1u64 << size) - 1)) as u32)
}

fn signed(v: u32, size: u8) -> i32 {
    let s = 32 - u32::from(size);
    ((v << s) as i32) >> s
}

/// What one report says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct State {
    /// Keys held (keyboard usages 4-0xE7), a bit each.
    pub keys: [u32; 8],
    /// Buttons held (bit 0 the first).
    pub buttons: u32,
    /// Motion since the last report.
    pub dx: i32,
    /// Motion since the last report.
    pub dy: i32,
    /// The wheel since the last report.
    pub wheel: i32,
    /// The media key held (a consumer usage), 0 for none.
    pub media: u16,
    /// A game controller's D-pad (the hat switch, generic desktop 0x39):
    /// 0 up, then clockwise in eighths to 7 up-left; [`HAT_NONE`] when
    /// released (a hat's out-of-range value).
    pub hat: u8,
    /// The second stick (Z, Rz) and the analog triggers (Rx, Ry), as sent.
    pub z: i32,
    /// The second stick's other axis.
    pub rz: i32,
    /// The left trigger's pull.
    pub rx: i32,
    /// The right trigger's pull.
    pub ry: i32,
    /// Every absolute axis as sent, in the order Windows' DirectInput
    /// numbers them (and SDL's controller database with it): X, Y, Z, Rx,
    /// Ry, Rz, slider, dial. [`Layout::axes`] says which are there.
    pub axes: [i32; AXES],
}

/// Axes kept in [`State::axes`].
pub const AXES: usize = 8;

/// Which of [`State::axes`] a device has, and each one's range.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Axes {
    /// A bit for each axis the device sends (bit 0 X).
    pub present: u8,
    /// Each axis's logical minimum.
    pub min: [i32; AXES],
    /// Each axis's logical maximum.
    pub max: [i32; AXES],
}

/// [`State::axes`]' slot for a generic desktop usage (X 0x30 to dial 0x37).
#[must_use]
pub const fn axis_slot(usage: u16) -> Option<usize> {
    match usage {
        0x30..=0x37 => Some((usage - 0x30) as usize),
        _ => None,
    }
}

/// [`State::hat`] with the D-pad released.
pub const HAT_NONE: u8 = 8;

impl Default for State {
    /// Nothing held, the D-pad released (a derived default would say "up").
    fn default() -> Self {
        Self {
            keys: [0; 8],
            buttons: 0,
            dx: 0,
            dy: 0,
            wheel: 0,
            media: 0,
            hat: HAT_NONE,
            z: 0,
            rz: 0,
            rx: 0,
            ry: 0,
            axes: [0; AXES],
        }
    }
}

impl State {
    /// Whether keyboard usage `u` is held.
    #[must_use]
    pub fn key(&self, u: u8) -> bool {
        self.keys[usize::from(u / 32)] & (1 << (u % 32)) != 0
    }

    fn set_key(&mut self, u: u32) {
        if (4..=0xE7).contains(&u) {
            self.keys[(u / 32) as usize] |= 1 << (u % 32);
        }
    }
}

/// Why a report was passed over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skip {
    /// Too long, too short for its fields, or no fields for its ID.
    Malformed,
    /// A keyboard's ErrorRollOver (too many keys): the last state stands.
    Rollover,
}

/// Reads an input report (with its ID byte when the layout has IDs) into
/// a state. Motion and wheel are this report's alone; keys, buttons and
/// media are what is held now.
pub fn read(l: &Layout, report: &[u8]) -> Result<State, Skip> {
    if report.len() > MAX_REPORT {
        return Err(Skip::Malformed);
    }
    let (id, data) = if l.ids {
        let (&id, d) = report.split_first().ok_or(Skip::Malformed)?;
        (id, d)
    } else {
        (0, report)
    };
    let mut s = State::default();
    let mut any = false;
    for f in l.fields().iter().filter(|f| f.id == id) {
        any = true;
        for i in 0..u32::from(f.count) {
            let at = u32::from(f.at) + i * u32::from(f.size);
            let v = bits(data, at, f.size).ok_or(Skip::Malformed)?;
            if f.array {
                // The value counts usages from the logical minimum; one
                // outside the field's usages is "none".
                let u = i64::from(f.usage) + i64::from(v) - i64::from(f.min);
                if u < i64::from(f.usage) || u > i64::from(f.usage_max) || u == 0 {
                    continue;
                }
                let u = u as u32;
                match f.page {
                    page::KEYS if u == 1 => return Err(Skip::Rollover),
                    page::KEYS => s.set_key(u),
                    page::CONSUMER => s.media = u as u16,
                    page::BUTTONS if (1..=32).contains(&u) => s.buttons |= 1 << (u - 1),
                    _ => {}
                }
                continue;
            }
            // A variable with a usage range: value `i` is usage `min + i`.
            let Some(u) = f.usage.checked_add(i as u16).filter(|&u| u <= f.usage_max) else {
                continue;
            };
            let sv = if f.signed {
                signed(v, f.size)
            } else {
                v as i32
            };
            match (f.page, u) {
                (page::KEYS, _) if v != 0 => s.set_key(u32::from(u)),
                (page::BUTTONS, 1..=32) if v != 0 => s.buttons |= 1 << (u - 1),
                (page::DESKTOP, 0x30..=0x37) if !f.relative => {
                    s.axes[usize::from(u - 0x30)] = sv;
                    match u {
                        0x30 => s.dx = sv,
                        0x31 => s.dy = sv,
                        0x32 => s.z = sv,
                        0x33 => s.rx = sv,
                        0x34 => s.ry = sv,
                        0x35 => s.rz = sv,
                        _ => {}
                    }
                }
                (page::DESKTOP, 0x30) => s.dx = sv,
                (page::DESKTOP, 0x31) => s.dy = sv,
                (page::DESKTOP, 0x38) => s.wheel = sv,
                (page::DESKTOP, 0x32) => s.z = sv,
                (page::DESKTOP, 0x33) => s.rx = sv,
                (page::DESKTOP, 0x34) => s.ry = sv,
                (page::DESKTOP, 0x35) => s.rz = sv,
                // the hat counts from its logical minimum; anything past
                // eight directions is "released" (the PS4 controller
                // sends 8, the X51v 2026-12-10)
                (page::DESKTOP, 0x39) => {
                    let d = i64::from(sv) - i64::from(f.min);
                    s.hat = if (0..8).contains(&d) {
                        d as u8
                    } else {
                        HAT_NONE
                    };
                }
                (page::CONSUMER, _) if v != 0 => s.media = u,
                _ => {}
            }
        }
    }
    if any { Ok(s) } else { Err(Skip::Malformed) }
}

/// [`read`], and what was held `before` that the report says nothing of
/// ([`keep`]): what is held now, over both USB and Bluetooth (R1127).
///
/// # Errors
/// As [`read`].
pub fn read_held(l: &Layout, report: &[u8], before: &State) -> Result<State, Skip> {
    let mut now = read(l, report)?;
    keep(l, report, before, &mut now);
    Ok(now)
}

/// Completes `now`, read from `report`, with what was held `before` and the
/// report says nothing of: a keyboard sending its keys in one report ID and
/// its media keys in another keeps a held Shift while its volume turns, and
/// a controller whose Guide key has its own keeps its stick, D-pad and
/// buttons. Motion is each report's alone.
fn keep(l: &Layout, report: &[u8], before: &State, now: &mut State) {
    if !l.ids {
        return;
    }
    let id = report.first().copied().unwrap_or(0);
    let says = |page: u16| l.fields().iter().any(|f| f.id == id && f.page == page);
    if !says(page::KEYS) {
        now.keys = before.keys;
    }
    if !says(page::BUTTONS) {
        now.buttons = before.buttons;
    }
    if !says(page::CONSUMER) {
        now.media = before.media;
    }
    // places (a stick's, the D-pad's), never a mouse's motion
    let place = |f: &&Field| f.page == page::DESKTOP && !f.relative;
    if l.fields().iter().any(|f| place(&f)) && !l.fields().iter().any(|f| f.id == id && place(&f)) {
        (now.axes, now.hat) = (before.axes, before.hat);
        (now.dx, now.dy, now.z) = (before.dx, before.dy, before.z);
        (now.rx, now.ry, now.rz) = (before.rx, before.ry, before.rz);
    }
}

/// The keys pressed and released between two states, each once, in
/// usage order: `(usage, pressed)`.
pub fn changes(before: &State, now: &State) -> impl Iterator<Item = (u8, bool)> {
    let (b, n) = (before.keys, now.keys);
    (0u16..256).filter_map(move |u| {
        let (w, m) = (usize::from(u / 32), 1u32 << (u % 32));
        let (was, is) = (b[w] & m != 0, n[w] & m != 0);
        (was != is).then_some((u as u8, is))
    })
}

#[cfg(test)]
mod tests;
