//! The Weather settings as a small stored record (docs/design/weather-settings-build.md
//! "The settings store"): what survives a reset, the station's key included since
//! version 2 (2026-10-31: a key entered once must keep working; R130's protected key
//! store replaces this).
//!
//! The record: `RPWS`, a version byte, the fields at fixed places, then a
//! CRC-32 of everything before it. A record that is short, damaged, of
//! another version or holding nonsense reads as the defaults (the key the
//! caller already has kept), never as half a setting.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile kept settings in the
//! registry hive, a database rewritten whole and lost with a cold boot; ours
//! is one fixed 760-byte record, checked as a whole, that any store (the
//! dock today, a card file later) keeps as plain bytes.
//!
//! Version 3 (2026-12-01, R447) adds Auto's two set times after the key,
//! a byte each in quarter hours (0-95): a version 2 or 1 record still
//! reads, with the fresh install's times.

use crate::Name;
use crate::settings::{Appearance, PLACES_MAX, Place, Provider, Settings, Station};

/// The record's length.
pub const LEN: usize = HEAD + PLACES_MAX * PLACE + KEY + TIMES + 4;
/// Version 2's length (no set times): still read, and still taken by the
/// dock from an image written before version 3.
pub const LEN_V2: usize = HEAD + PLACES_MAX * PLACE + KEY + 4;
/// Version 1's length (no key): still read.
const LEN_V1: usize = HEAD + PLACES_MAX * PLACE + 4;
/// Auto's set times: light from, dark from, in quarter hours.
const TIMES: usize = 2;
/// A day's quarter hours.
const QUARTERS: u8 = 96;
/// The key: its length, then up to [`KEY_MAX`] bytes.
const KEY: usize = 1 + crate::settings::KEY_MAX;
const MAGIC: &[u8; 4] = b"RPWS";
/// The appearance byte's top bit: the living sky off.
const SKY_OFF: u8 = 0x80;
/// The next: its small clouds (R1274; a record from before reads as large).
const SMALL_CLOUDS: u8 = 0x40;
/// The units byte's bit 0: metric. Bit 1: the clock chosen (a record from
/// before it has none, and reads as its region's clock); bit 2: 12-hour;
/// bit 3: the sky left alone keeps moving (without it, it stops).
const METRIC: u8 = 1;
const CLOCK_SET: u8 = 2;
const CLOCK12: u8 = 4;
const SKY_KEEPS: u8 = 8;
const VERSION: u8 = 3;
/// The magic, version and the single-byte fields.
const HEAD: usize = 16;
/// A place: name and area (a length byte and 32 bytes each), latitude and
/// longitude (4 bytes each, little-endian).
const PLACE: usize = 2 * 33 + 8;

/// `s` as a record.
#[must_use]
pub fn encode(s: &Settings) -> [u8; LEN] {
    let mut r = [0u8; LEN];
    r[..4].copy_from_slice(MAGIC);
    r[4] = VERSION;
    r[5] = s.region;
    r[6] = (if s.metric { METRIC } else { 0 })
        | CLOCK_SET
        | if s.clock12 { CLOCK12 } else { 0 }
        | if s.sky_keeps { SKY_KEEPS } else { 0 };
    r[7] = s.n_places;
    r[8] = s.current;
    r[9] = s.home;
    r[10] = s.provider as u8;
    r[11] = match s.station {
        Station::None => 0,
        Station::Tempest => 1,
    };
    r[12] = s.refresh;
    r[13] = s.pack;
    // Byte 14 held the radar's own map choice until 2026-11-06 (the user:
    // the map follows the appearance), written 0 since; from 2026-12-01
    // Auto's schedule, 1 at set times (a record from before reads as by
    // the sun, an image from before ignores it: no new version or length).
    r[14] = u8::from(s.set_times);
    // The living sky's off in the appearance byte's top bit (a record
    // from before it reads as on, no new version or length).
    r[15] = s.appearance as u8
        | if s.living_sky { 0 } else { SKY_OFF }
        | if s.small_clouds { SMALL_CLOUDS } else { 0 };
    for (k, p) in s.places.iter().enumerate() {
        let at = HEAD + k * PLACE;
        put_name(&mut r[at..at + 33], &p.name);
        put_name(&mut r[at + 33..at + 66], &p.area);
        r[at + 66..at + 70].copy_from_slice(&p.lat.to_le_bytes());
        r[at + 70..at + 74].copy_from_slice(&p.lon.to_le_bytes());
    }
    let at = HEAD + PLACES_MAX * PLACE;
    let k = s.tempest_key.expose();
    r[at] = k.len() as u8;
    r[at + 1..at + 1 + k.len()].copy_from_slice(k);
    let at = HEAD + PLACES_MAX * PLACE + KEY;
    r[at] = quarter(s.light_from);
    r[at + 1] = quarter(s.dark_from);
    let crc = crc32(&r[..LEN - 4]);
    r[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
    r
}

/// The settings a record holds, with `key` as the station's key; the
/// defaults (and `key`) when it isn't a sound record of this version.
#[must_use]
pub fn decode(r: &[u8], key: crate::settings::Secret) -> Settings {
    let fallback = Settings {
        tempest_key: key,
        ..Settings::DEFAULT
    };
    let n = r.len();
    let sound = (n == LEN && r.get(4) == Some(&VERSION))
        || (n == LEN_V2 && r.get(4) == Some(&2))
        || (n == LEN_V1 && r.get(4) == Some(&1));
    if !sound || &r[..4] != MAGIC {
        return fallback;
    }
    let crc = u32::from_le_bytes([r[n - 4], r[n - 3], r[n - 2], r[n - 1]]);
    if crc != crc32(&r[..n - 4]) {
        return fallback;
    }
    // Version 2's key, if it holds one (a bad one: the caller's kept).
    let at = HEAD + PLACES_MAX * PLACE;
    let key = if n >= LEN_V2 {
        let k = usize::from(r[at]).min(crate::settings::KEY_MAX);
        crate::settings::Secret::new(&r[at + 1..at + 1 + k]).unwrap_or(key)
    } else {
        key
    };
    let mut s = Settings {
        region: r[5],
        metric: r[6] & METRIC != 0,
        n_places: r[7],
        current: r[8],
        home: r[9],
        provider: Provider::from_u8(r[10]),
        station: if r[11] == 1 {
            Station::Tempest
        } else {
            Station::None
        },
        refresh: r[12],
        pack: r[13],
        appearance: match r[15] & !(SKY_OFF | SMALL_CLOUDS) {
            1 => Appearance::Light,
            2 => Appearance::Dark,
            _ => Appearance::Auto,
        },
        living_sky: r[15] & SKY_OFF == 0,
        small_clouds: r[15] & SMALL_CLOUDS != 0,
        sky_keeps: r[6] & SKY_KEEPS != 0,
        set_times: r[14] == 1,
        tempest_key: key,
        light_from: if n == LEN {
            minutes(r[at + KEY], crate::settings::LIGHT_FROM)
        } else {
            crate::settings::LIGHT_FROM
        },
        dark_from: if n == LEN {
            minutes(r[at + KEY + 1], crate::settings::DARK_FROM)
        } else {
            crate::settings::DARK_FROM
        },
        ..Settings::DEFAULT
    };
    for (k, p) in s.places.iter_mut().enumerate() {
        let at = HEAD + k * PLACE;
        let le = |i: usize| i32::from_le_bytes([r[i], r[i + 1], r[i + 2], r[i + 3]]);
        *p = Place {
            name: get_name(&r[at..at + 33]),
            area: get_name(&r[at + 33..at + 66]),
            lat: le(at + 66),
            lon: le(at + 70),
        };
    }
    // Unused slots blank, used ones real (else the defaults).
    for p in s.places.iter_mut().skip(usize::from(s.n_places)) {
        *p = Place::NONE;
    }
    s.clock12 = if r[6] & CLOCK_SET != 0 {
        r[6] & CLOCK12 != 0
    } else {
        s.region_info().clock12
    };
    s.tidy();
    s
}

/// Minutes of the day as quarter hours (to the quarter below).
fn quarter(m: u16) -> u8 {
    (m.min(24 * 60 - 1) / 15) as u8
}

/// A stored quarter hour as minutes; `or` when it is no time of day.
fn minutes(q: u8, or: u16) -> u16 {
    if q < QUARTERS { u16::from(q) * 15 } else { or }
}

fn put_name(out: &mut [u8], n: &Name) {
    let b = n.as_bytes();
    out[0] = b.len() as u8;
    out[1..=b.len()].copy_from_slice(b);
}

fn get_name(b: &[u8]) -> Name {
    let n = usize::from(b[0]).min(32);
    // Checked again: a record from anywhere holds only what is drawn.
    Name::from_text(&b[1..=n])
}

/// CRC-32 (IEEE 802.3, the zlib and PNG one), bit by bit: the record is
/// 760 bytes, read once at start.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Secret;

    fn sample() -> Settings {
        let mut s = Settings::DEFAULT;
        s.next_region();
        s.metric = false;
        assert!(s.add_place(Place {
            name: Name::new("Harborview"),
            area: Name::new("Oregon, US"),
            lat: 44_123,
            lon: -123_123,
        }));
        s.home = 1;
        s.provider = Provider::MetNo;
        s.station = Station::Tempest;
        s.refresh = 1;
        s.appearance = Appearance::Light;
        s.living_sky = false;
        s.small_clouds = true;
        s.sky_keeps = true;
        s.set_times = true;
        s.light_from = 6 * 60 + 45;
        s.dark_from = 21 * 60 + 30;
        s.tempest_key = Secret::new(b"secret-token-1234").unwrap();
        s
    }

    fn same(a: &Settings, b: &Settings) {
        assert_eq!(
            (a.region, a.metric, a.clock12, a.n_places, a.current, a.home),
            (b.region, b.metric, b.clock12, b.n_places, b.current, b.home)
        );
        assert_eq!(
            (a.provider, a.station, a.refresh, a.pack),
            (b.provider, b.station, b.refresh, b.pack)
        );
        assert_eq!(
            (
                a.appearance,
                (a.living_sky, a.small_clouds, a.sky_keeps),
                a.set_times,
                a.places
            ),
            (
                b.appearance,
                (b.living_sky, b.small_clouds, b.sky_keeps),
                b.set_times,
                b.places
            )
        );
        assert_eq!((a.light_from, a.dark_from), (b.light_from, b.dark_from));
    }

    #[test]
    fn auto_at_set_times_rides_byte_14_and_old_records_read_by_the_sun() {
        let s = sample();
        let r = encode(&s);
        assert_eq!(r[14], 1);
        assert!(decode(&r, Secret::NONE).set_times);
        // A record from before (byte 14 written 0): by the sun.
        let mut old = r;
        old[14] = 0;
        let crc = crc32(&old[..LEN - 4]);
        old[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        assert!(!decode(&old, Secret::NONE).set_times);
        // Any other value (damage that kept the CRC right): not set times.
        old[14] = 7;
        let crc = crc32(&old[..LEN - 4]);
        old[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        assert!(!decode(&old, Secret::NONE).set_times);
    }

    #[test]
    fn a_record_round_trips_with_its_key_and_reads_version_1() {
        // (Version 1 holds no set times: the sample keeps the defaults.)
        let s = Settings {
            light_from: crate::settings::LIGHT_FROM,
            dark_from: crate::settings::DARK_FROM,
            ..sample()
        };
        let r = encode(&s);
        assert_eq!((LEN_V2, LEN), (825, 827));
        let back = decode(&r, Secret::NONE);
        same(&back, &s);
        assert_eq!(back.tempest_key.expose(), b"secret-token-1234");
        // A version 1 record (no key): read, the caller's key kept.
        let mut v1 = [0u8; LEN_V1];
        v1[..LEN_V1 - 4].copy_from_slice(&r[..LEN_V1 - 4]);
        v1[4] = 1;
        let crc = crc32(&v1[..LEN_V1 - 4]);
        v1[LEN_V1 - 4..].copy_from_slice(&crc.to_le_bytes());
        let old = decode(&v1, Secret::new(b"kept").unwrap());
        same(&old, &s);
        assert_eq!(old.tempest_key.expose(), b"kept");
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn the_set_times_ride_version_3_and_older_records_get_seven_to_seven() {
        let s = sample();
        let r = encode(&s);
        assert_eq!(r[4], 3);
        let back = decode(&r, Secret::NONE);
        assert_eq!((back.light_from, back.dark_from), (405, 1290));
        // A version 2 record (no times): read, 7:00 AM to 7:00 PM.
        let mut v2 = [0u8; LEN_V2];
        v2[..LEN_V2 - 4].copy_from_slice(&r[..LEN_V2 - 4]);
        v2[4] = 2;
        let crc = crc32(&v2[..LEN_V2 - 4]);
        v2[LEN_V2 - 4..].copy_from_slice(&crc.to_le_bytes());
        let old = decode(&v2, Secret::NONE);
        assert!(old.set_times && old.tempest_key.expose() == b"secret-token-1234");
        assert_eq!(
            (old.light_from, old.dark_from),
            (crate::settings::LIGHT_FROM, crate::settings::DARK_FROM)
        );
        // A version 2 length claiming version 3: the defaults.
        v2[4] = 3;
        let crc = crc32(&v2[..LEN_V2 - 4]);
        v2[LEN_V2 - 4..].copy_from_slice(&crc.to_le_bytes());
        same(&decode(&v2, Secret::NONE), &Settings::DEFAULT);
        // A quarter hour past the day (damage that kept the CRC right):
        // that time's default, the other kept.
        let mut bad = r;
        bad[LEN - 6] = 96;
        let crc = crc32(&bad[..LEN - 4]);
        bad[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        let d = decode(&bad, Secret::NONE);
        assert_eq!(
            (d.light_from, d.dark_from),
            (crate::settings::LIGHT_FROM, 1290)
        );
        // Every quarter hour of the day round-trips.
        let mut t = sample();
        for q in 0..96u16 {
            t.light_from = q * 15;
            t.dark_from = 1425 - q * 15;
            let d = decode(&encode(&t), Secret::NONE);
            assert_eq!((d.light_from, d.dark_from), (t.light_from, t.dark_from));
        }
    }

    #[test]
    fn night_at_follows_either_order_and_equal_times_never_change() {
        use crate::settings::night_at;
        // 7:00 AM to 7:00 PM.
        assert!(night_at(419, 420, 1140) && !night_at(420, 420, 1140));
        assert!(!night_at(1139, 420, 1140) && night_at(1140, 420, 1140));
        // Wrapping midnight: light from 10:00 PM, dark from 2:00 PM.
        assert!(!night_at(1320, 1320, 840) && !night_at(0, 1320, 840));
        assert!(!night_at(839, 1320, 840) && night_at(840, 1320, 840));
        assert!(night_at(1319, 1320, 840));
        // Equal: always the light look.
        assert!((0..1440).all(|m| !night_at(m, 600, 600)));
    }

    #[test]
    fn the_clock_is_kept_and_a_record_from_before_it_reads_the_regions() {
        let mut s = Settings::DEFAULT;
        // Germany (24-hour) with the 12-hour clock chosen: kept.
        s.region = 4;
        s.metric = true;
        s.clock12 = true;
        let mut r = encode(&s);
        assert!(decode(&r, Secret::NONE).clock12);
        s.region = 0;
        s.clock12 = false;
        assert!(!decode(&encode(&s), Secret::NONE).clock12, "US, 24-hour");
        // Written before the clock was a setting: bits 1 and 2 clear, the
        // region's clock read (Germany: 24-hour).
        r[6] &= METRIC;
        let crc = crc32(&r[..LEN - 4]);
        r[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        let old = decode(&r, Secret::NONE);
        assert!(old.metric && !old.clock12);
    }

    #[test]
    fn a_damaged_record_reads_as_the_defaults_never_half_a_setting() {
        let r = encode(&sample());
        let key = Secret::new(b"kept").unwrap();
        // Every truncation, every flipped bit.
        for n in 0..LEN {
            let d = decode(&r[..n], key);
            same(&d, &Settings::DEFAULT);
            assert_eq!(d.tempest_key.expose(), b"kept");
        }
        for i in 0..LEN {
            for bit in 0..8 {
                let mut bad = r;
                bad[i] ^= 1 << bit;
                same(&decode(&bad, key), &Settings::DEFAULT);
            }
        }
    }

    #[test]
    fn a_sound_record_with_nonsense_in_it_is_made_sane() {
        // Correct CRC, but indexes past the end and a place out of range.
        let mut s = sample();
        s.current = 9;
        s.home = 200;
        s.n_places = 2;
        let mut r = encode(&s);
        r[8] = 9;
        r[9] = 200;
        let crc = crc32(&r[..LEN - 4]);
        r[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        let d = decode(&r, Secret::NONE);
        assert_eq!((d.current, d.home), (1, 1));
        s.places[1].lat = 95_000;
        let mut r = encode(&s);
        let crc = crc32(&r[..LEN - 4]);
        r[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        same(&decode(&r, Secret::NONE), &Settings::DEFAULT);
    }

    #[test]
    fn places_add_pick_and_remove_with_current_and_home_following() {
        let mut s = Settings::DEFAULT;
        let p = |n: &str, lat| Place {
            name: Name::new(n),
            area: Name::new("X"),
            lat,
            lon: 0,
        };
        assert!(s.add_place(p("A", 1)));
        assert!(s.add_place(p("B", 2)));
        assert_eq!((s.n_places, s.current), (3, 2));
        // Already kept: picked, not added.
        assert!(s.add_place(p("A", 1)));
        assert_eq!((s.n_places, s.current), (3, 1));
        s.home = 2;
        s.remove_place(1);
        assert_eq!(s.places()[1].name.as_str(), "B");
        assert_eq!((s.n_places, s.current, s.home), (2, 0, 1));
        for k in 0..20 {
            let _ = s.add_place(Place {
                name: Name::from_text(&[b'C', b'a' + k as u8]),
                ..p("C", k)
            });
        }
        assert_eq!(s.n_places as usize, PLACES_MAX);
        assert!(!s.add_place(p("full", 99)));
        // Never the last one.
        let mut one = Settings::DEFAULT;
        one.remove_place(0);
        assert_eq!(one.n_places, 1);
    }
}
