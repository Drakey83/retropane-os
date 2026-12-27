//! The PC's packer (`cargo xtask devdb`): SDL's `gamecontrollerdb.txt`
//! and Android's `interop_database.conf` into the OS's tables
//! (`data/`). Every row
//! is accounted for: kept, merged, or skipped with its reason counted.

use crate::usb::{ANY, KEYS_NAME, Usb, flag};
use crate::{NAMES, Pad, by, quirk, source};
use rp_hid::keymap::{KeyMap, MAP_KEYS};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// What a pack kept and why it skipped the rest.
#[derive(Default, Debug)]
pub struct Report {
    /// Records written.
    pub kept: usize,
    /// Skipped rows, by reason.
    pub skipped: BTreeMap<&'static str, usize>,
}

impl Report {
    fn skip(&mut self, why: &'static str) {
        *self.skipped.entry(why).or_default() += 1;
    }

    /// One line for the log.
    #[must_use]
    pub fn line(&self) -> String {
        let mut s = format!("{} kept", self.kept);
        for (why, n) in &self.skipped {
            let _ = write!(s, ", {n} {why}");
        }
        s
    }
}

/// One mapping's value (`b3`, `a1~`, `+a2`, `-a2`, `h0.4`) as a source.
#[must_use]
pub fn parse_source(v: &str) -> Option<u8> {
    let (half, v) = match v.as_bytes().first()? {
        b'+' => (source::PLUS, &v[1..]),
        b'-' => (source::MINUS, &v[1..]),
        _ => (0, v),
    };
    let (inv, v) = match v.strip_suffix('~') {
        Some(v) => (source::INVERT, v),
        None => (0, v),
    };
    let (kind, n) = v.split_at(1);
    match kind {
        "b" if half == 0 && inv == 0 => {
            let n: u8 = n.parse().ok()?;
            (n < 32).then_some(source::BUTTON | n)
        }
        "a" => {
            let n: u8 = n.parse().ok()?;
            (n < 16).then_some(source::AXIS | half | inv | n)
        }
        "h" if half == 0 && inv == 0 => {
            let (h, m) = n.split_once('.')?;
            let (h, m): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
            (h < 4 && (1..16).contains(&m)).then_some(source::HAT | h << 4 | m)
        }
        _ => None,
    }
}

/// The vendor and product in an SDL GUID (`bbbbcccc vvvv0000 pppp0000
/// ...`, little-endian halves), when it carries them.
#[must_use]
pub fn guid_ids(g: &str) -> Option<(u16, u16)> {
    if g.len() != 32 || !g.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&g[2 * i..2 * i + 2], 16).ok();
    let w = |i: usize| Some(u16::from_le_bytes([byte(i)?, byte(i + 1)?]));
    let bus = w(0)?;
    // USB (3) and Bluetooth (5); a zero pair where the IDs' high halves go
    if !matches!(bus, 3 | 5) || w(6)? != 0 || w(10)? != 0 {
        return None;
    }
    let (v, p) = (w(4)?, w(8)?);
    (v != 0).then_some((v, p))
}

/// SDL's database packed: its Windows rows (numbered as `rp-hid` reads a
/// descriptor), one record per vendor and product (the first row wins, as
/// in SDL), sorted.
#[must_use]
pub fn pads(text: &str) -> (Vec<u8>, Report) {
    let mut rep = Report::default();
    let mut out: BTreeMap<(u16, u16), Pad> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut f = line.split(',');
        let (Some(guid), Some(_name)) = (f.next(), f.next()) else {
            rep.skip("malformed");
            continue;
        };
        let rest: Vec<&str> = f.filter(|s| !s.is_empty()).collect();
        if !rest.contains(&"platform:Windows") {
            // Linux numbers by evdev codes, macOS by IOKit: not a
            // descriptor's order
            rep.skip("other platform");
            continue;
        }
        let Some((v, p)) = guid_ids(guid) else {
            rep.skip("no vendor and product (XInput, or a made-up GUID)");
            continue;
        };
        if out.contains_key(&(v, p)) {
            rep.skip("a second row for the same IDs");
            continue;
        }
        let mut map = [source::NONE; 27];
        let mut bad = false;
        for kv in &rest {
            let Some((k, val)) = kv.split_once(':') else {
                bad = true;
                continue;
            };
            let Some(t) = NAMES.iter().position(|n| *n == k) else {
                // platform, crc, hint, an output half, misc2-6
                continue;
            };
            match parse_source(val) {
                Some(s) => map[t] = s,
                None => bad = true,
            }
        }
        if bad {
            rep.skip("a value not understood");
            continue;
        }
        out.insert(
            (v, p),
            Pad {
                vendor: v,
                product: p,
                map,
            },
        );
    }
    rep.kept = out.len();
    (pads_table(&out.into_values().collect::<Vec<_>>()), rep)
}

/// A layout's bytes against `base`: the controls that differ.
fn moved(map: &[u8; 27], base: &[u8; 27]) -> usize {
    map.iter().zip(base).filter(|(a, b)| a != b).count()
}

/// Sorted controllers in [`crate::find_pad_in`]'s form. The bases are chosen
/// one at a time, each the layout that saves the most as the next base,
/// until one saves less than its own 27 bytes (32 fit).
fn pads_table(pads: &[Pad]) -> Vec<u8> {
    let mut count: BTreeMap<[u8; 27], usize> = BTreeMap::new();
    for p in pads {
        *count.entry(p.map).or_default() += 1;
    }
    let mut maps: Vec<_> = count.into_iter().collect();
    maps.sort_by_key(|(m, n)| (std::cmp::Reverse(*n), *m));
    let maps: Vec<[u8; 27]> = maps.into_iter().map(|(m, _)| m).collect();
    let mut bases = vec![Pad::standard().map];
    let mut cost: Vec<usize> = maps.iter().map(|m| moved(m, &bases[0])).collect();
    while bases.len() < 32 {
        let saves = |b: &[u8; 27]| -> usize {
            let each = maps.iter().zip(&cost);
            each.map(|(m, c)| c.saturating_sub(moved(m, b))).sum()
        };
        let Some(best) = maps.iter().max_by_key(|m| saves(m)) else {
            break;
        };
        if saves(best) <= 27 {
            break;
        }
        for (m, c) in maps.iter().zip(&mut cost) {
            *c = (*c).min(moved(m, best));
        }
        bases.push(*best);
    }
    let mut b = vec![bases.len() as u8];
    b.extend(bases.iter().flatten());
    // a vendor of more than 255 products goes on in a second block
    let blocks: Vec<&[Pad]> = pads
        .chunk_by(|a, b| a.vendor == b.vendor)
        .flat_map(|v| v.chunks(255))
        .collect();
    b.push(u8::try_from(blocks.len()).expect("past 255 vendors: widen the count"));
    for v in blocks {
        b.extend(v[0].vendor.to_le_bytes());
        b.push(v.len() as u8);
        for p in v {
            b.extend(p.product.to_le_bytes());
            let i = maps.iter().position(|m| *m == p.map).unwrap_or(0);
            if i >= 0x80 {
                b.push(0x80 | (i >> 8) as u8);
            }
            b.push(i as u8);
        }
    }
    for m in &maps {
        let best = (0..bases.len()).min_by_key(|i| moved(m, &bases[*i]));
        let k = best.unwrap_or(0);
        let mut mark = (k as u32) << 27;
        let mut own = vec![];
        for (i, (a, x)) in m.iter().zip(&bases[k]).enumerate() {
            if a != x {
                mark |= 1 << i;
                own.push(*a);
            }
        }
        b.extend(mark.to_le_bytes());
        b.extend(own);
    }
    b
}

/// Android's section names and the bits they set here (the rest are Low
/// Energy's, or profiles this host doesn't have).
pub const SECTIONS: &[(&str, u32)] = &[
    ("INTEROP_DISABLE_ROLE_SWITCH", quirk::NO_ROLE_SWITCH),
    ("INTEROP_DISABLE_ROLE_SWITCH_POLICY", quirk::NO_ROLE_SWITCH),
    (
        "INTEROP_DISABLE_ROLE_SWITCH_DURING_CONNECTION",
        quirk::NO_ROLE_SWITCH,
    ),
    ("INTEROP_DISABLE_SNIFF", quirk::NO_SNIFF),
    ("INTEROP_DISABLE_SNIFF_DURING_SCO", quirk::NO_SNIFF_IN_CALL),
    (
        "INTEROP_DISABLE_SNIFF_LINK_DURING_SCO",
        quirk::NO_SNIFF_IN_CALL,
    ),
    ("INTEROP_DISABLE_SNIFF_DURING_CALL", quirk::NO_SNIFF_IN_CALL),
    (
        "INTEROP_KEYBOARD_REQUIRES_FIXED_PIN",
        quirk::FIXED_PIN_KEYBOARD,
    ),
    ("INTEROP_DISABLE_AUTO_PAIRING", quirk::NO_AUTO_PAIRING),
    ("INTEROP_AUTO_RETRY_PAIRING", quirk::RETRY_PAIRING),
    ("INTEROP_DISABLE_ABSOLUTE_VOLUME", quirk::NO_ABSOLUTE_VOLUME),
    (
        "INTEROP_DISABLE_AVDTP_RECONFIGURE",
        quirk::NO_AVDTP_RECONFIGURE,
    ),
    ("INTEROP_DISABLE_NAME_REQUEST", quirk::NO_NAME_REQUEST),
    ("INTEROP_DISABLE_HF_INDICATOR", quirk::NO_HF_INDICATORS),
    (
        "INTEROP_DISABLE_CODEC_NEGOTIATION",
        quirk::NO_CODEC_NEGOTIATION,
    ),
    (
        "INTEROP_RETRY_SCO_AFTER_REMOTE_REJECT_SCO",
        quirk::RETRY_SCO,
    ),
    (
        "INTEROP_DISABLE_AUTH_FOR_HID_POINTING",
        quirk::NO_AUTH_POINTING,
    ),
    ("INTEROP_AVRCP_1_3_ONLY", quirk::AVRCP_13),
    ("INTEROP_AVRCP_1_4_ONLY", quirk::AVRCP_14),
    (
        "INTEROP_A2DP_SKIP_SDP_DURING_RECONNECTION",
        quirk::A2DP_NO_SDP_ON_RECONNECT,
    ),
    (
        "INTEROP_HID_HOST_LIMIT_SNIFF_INTERVAL",
        quirk::HID_SHORT_SNIFF,
    ),
    ("INTEROP_SLC_SKIP_BIND_COMMAND", quirk::SLC_NO_BIND),
    ("INTEROP_DISABLE_HF_PROFILE", quirk::NO_HANDS_FREE),
    ("INTEROP_INCREASE_AG_CONN_TIMEOUT", quirk::SLOW_HFP_CONNECT),
    (
        "INTEROP_DISABLE_CONNECTION_AFTER_COLLISION",
        quirk::NO_RECONNECT_AFTER_COLLISION,
    ),
    (
        "INTEROP_DISABLE_PLAYER_APPLICATION_SETTING_CMDS",
        quirk::NO_PLAYER_SETTINGS,
    ),
    ("INTEROP_CHANGE_HID_VID_PID", quirk::HID_ID_FIXED),
    ("INTEROP_DELAY_SCO_FOR_MT_CALL", quirk::DELAY_SCO),
    ("INTEROP_DELAY_SCO_FOR_MO_CALL", quirk::DELAY_SCO),
];

fn hex16(s: &str) -> Option<u16> {
    let s = s.trim();
    let s = s
        .strip_prefix("0X")
        .or_else(|| s.strip_prefix("0x"))
        .unwrap_or(s);
    u16::from_str_radix(s, 16).ok()
}

/// Android's interop list packed: the sections meaning something here,
/// records with the same key merged (their bits together), sorted.
#[must_use]
pub fn quirks(text: &str) -> (Vec<u8>, Report) {
    let mut rep = Report::default();
    let mut out: BTreeMap<(u8, Vec<u8>), u32> = BTreeMap::new();
    let mut bits = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            bits = SECTIONS.iter().find(|(n, _)| *n == sec).map(|(_, b)| *b);
            continue;
        }
        let Some(b) = bits else {
            rep.skip("Low Energy's or another profile's");
            continue;
        };
        let Some((key, kind)) = line.rsplit_once('=') else {
            rep.skip("malformed");
            continue;
        };
        let (key, kind) = (key.trim(), kind.trim().to_ascii_lowercase());
        let rec = match kind.as_str() {
            "address_based" => {
                let bytes: Option<Vec<u8>> = key
                    .split(':')
                    .map(|h| u8::from_str_radix(h, 16).ok())
                    .collect();
                bytes
                    .filter(|b| (3..=4).contains(&b.len()))
                    .map(|b| (by::ADDRESS, b))
            }
            "name_based" => (!key.is_empty()).then(|| (by::NAME, key.as_bytes().to_vec())),
            "vndr_prdt_based" => key.split_once('-').and_then(|(v, p)| {
                let (v, p) = (hex16(v)?, hex16(p)?);
                Some((by::IDS, [v.to_be_bytes(), p.to_be_bytes()].concat()))
            }),
            "manufacturer_based" => hex16(key).map(|m| (by::MAKER, m.to_be_bytes().to_vec())),
            _ => {
                rep.skip("a kind not used here (latency, version, range)");
                continue;
            }
        };
        let Some(k) = rec else {
            rep.skip("a key not understood");
            continue;
        };
        if k.1.len() > crate::KEY {
            rep.skip("a name past 32 bytes");
            continue;
        }
        *out.entry(k).or_default() |= b;
    }
    let mut sets: Vec<u32> = out.values().copied().collect();
    sets.sort_unstable();
    sets.dedup();
    let mut v = vec![u8::try_from(sets.len()).expect("past 255 sets: widen the count")];
    for s in &sets {
        v.extend(&s.to_le_bytes()[..3]);
    }
    for ((how, key), bits) in &out {
        v.push((how - 1) << 6 | (key.len() - 1) as u8);
        v.extend(key);
        v.push(sets.iter().position(|s| s == bits).unwrap_or(0) as u8);
    }
    rep.kept = out.len();
    (v, rep)
}

/// Our USB list (`lists/usb.txt`) packed: `vvvv:pppp flag... # why`, with
/// `*` for every product of a vendor. A row with no reason is refused: the
/// list holds only what a device was seen to need.
pub fn usb(text: &str) -> Result<Vec<u8>, String> {
    let mut out: BTreeMap<(u16, u16), Usb> = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let bad = |why: &str| format!("the USB list, line {}: {why}", n + 1);
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (row, why) = line.split_once('#').unwrap_or((line, ""));
        if why.trim().is_empty() {
            return Err(bad("no reason given"));
        }
        let mut f = row.split_whitespace();
        let (v, p) = f
            .next()
            .and_then(|i| i.split_once(':'))
            .ok_or_else(|| bad("no vendor:product"))?;
        let vendor = hex16(v).ok_or_else(|| bad("the vendor"))?;
        let product = if p == "*" {
            ANY
        } else {
            hex16(p)
                .filter(|p| *p != ANY)
                .ok_or_else(|| bad("the product"))?
        };
        let mut r = Usb {
            vendor,
            product,
            flags: 0,
            country: 0,
        };
        for w in f {
            if let Some(c) = w.strip_prefix("country=") {
                r.country = c.parse().map_err(|_| bad("the country"))?;
            } else {
                let i = flag::NAMES.iter().position(|x| *x == w);
                r.flags |= 1 << i.ok_or_else(|| bad("a flag not known"))?;
            }
        }
        if out.insert((vendor, product), r).is_some() {
            return Err(bad("a second row for the same IDs"));
        }
    }
    let mut b = vec![];
    for r in out.values() {
        b.extend(r.vendor.to_le_bytes());
        b.extend(r.product.to_le_bytes());
        b.extend(r.flags.to_le_bytes());
        b.push(r.country);
    }
    Ok(b)
}

/// Each row of keys on a layout's drawing, by usage, left to right.
const ROWS: [&[u8]; 4] = [
    &[
        0x35, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E,
    ],
    &[
        0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30,
    ],
    &[
        0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x32,
    ],
    &[
        0x64, 0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38,
    ],
];

/// Our layouts (`lists/keys.txt`) packed: `[name] country=n`, then twelve
/// rows as the keys sit: the four rows plain, with Shift, with AltGr; a
/// middle dot for a key that types nothing there.
pub fn keys(text: &str) -> Result<Vec<u8>, String> {
    let mut out: BTreeMap<u8, (String, KeyMap)> = BTreeMap::new();
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"));
    while let Some(head) = lines.next() {
        let (name, country) = head
            .strip_prefix('[')
            .and_then(|h| h.split_once("] country="))
            .and_then(|(n, c)| Some((n, c.parse::<u8>().ok().filter(|c| *c > 0)?)))
            .ok_or_else(|| format!("the layouts: not a heading: {head}"))?;
        if name.len() > KEYS_NAME {
            return Err(format!("the layouts: {name}: a name past {KEYS_NAME}"));
        }
        let mut l = KeyMap {
            levels: [[0; MAP_KEYS]; 3],
        };
        for (level, map) in l.levels.iter_mut().enumerate() {
            for (r, keys) in ROWS.iter().enumerate() {
                let bad = |why: &str| format!("the {name} layout, level {level} row {r}: {why}");
                let row: Vec<char> = lines
                    .next()
                    .ok_or_else(|| bad("missing"))?
                    .chars()
                    .collect();
                if row.len() != keys.len() {
                    return Err(bad(&format!("{} keys, not {}", row.len(), keys.len())));
                }
                for (&c, &u) in row.iter().zip(*keys) {
                    let c = if c == '\u{b7}' { '\0' } else { c };
                    let v = u16::try_from(u32::from(c)).map_err(|_| bad("past UTF-16's units"))?;
                    let slot = |u| KeyMap::slot(u).ok_or_else(|| bad("a usage"));
                    map[slot(u)?] = v;
                    if u == 0x32 {
                        // keyboards say either for the same key
                        map[slot(0x31)?] = v;
                    }
                }
            }
        }
        if out.insert(country, (name.into(), l)).is_some() {
            return Err(format!("the layouts: country {country} twice"));
        }
    }
    let mut b = vec![];
    for (country, (name, l)) in &out {
        b.extend([*country, name.len() as u8]);
        b.extend(name.bytes());
        let keys = l.levels.iter().flatten();
        let differ: Vec<(usize, u16)> = keys
            .zip(KeyMap::US.levels.iter().flatten())
            .enumerate()
            .filter(|(_, (a, us))| a != us)
            .map(|(i, (a, _))| (i, *a))
            .collect();
        b.push(differ.len() as u8);
        for (i, c) in differ {
            let c = char::from_u32(c.into()).ok_or("the layouts: half a character")?;
            b.push(i as u8);
            b.extend(c.encode_utf8(&mut [0; 4]).bytes());
        }
    }
    Ok(b)
}
