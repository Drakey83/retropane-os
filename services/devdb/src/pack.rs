//! The PC's packer (`cargo xtask devdb`): SDL's `gamecontrollerdb.txt`
//! and Android's `interop_database.conf` into the card's tables. Every row
//! is accounted for: kept, merged, or skipped with its reason counted.

use crate::{
    KIND_PADS, KIND_QUIRKS, NAMES, PAD_RECORD, Pad, QUIRK_RECORD, Quirk, by, header, quirk, source,
};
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
pub fn parse_source(v: &str) -> Option<u16> {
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
            let n: u16 = n.parse().ok()?;
            (n < 32).then_some(source::BUTTON | n)
        }
        "a" => {
            let n: u16 = n.parse().ok()?;
            (n < 16).then_some(source::AXIS | half | inv | n)
        }
        "h" if half == 0 && inv == 0 => {
            let (h, m) = n.split_once('.')?;
            let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
            (h < 16 && (1..16).contains(&m)).then_some(source::HAT | h << 4 | m)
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
        let (Some(guid), Some(name)) = (f.next(), f.next()) else {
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
        let mut map = [0u16; 27];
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
        out.insert((v, p), Pad::new(v, p, name, map));
    }
    let mut b = header(KIND_PADS, PAD_RECORD, out.len() as u32).to_vec();
    for p in out.values() {
        b.extend_from_slice(&p.to_bytes());
    }
    rep.kept = out.len();
    (b, rep)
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
    let mut v = header(KIND_QUIRKS, QUIRK_RECORD, out.len() as u32).to_vec();
    for ((how, key), bits) in &out {
        v.extend_from_slice(&Quirk::new(*how, key, *bits).to_bytes());
    }
    rep.kept = out.len();
    (v, rep)
}
