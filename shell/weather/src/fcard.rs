//! The forecast kept on the card (R155, sheet
//! docs/research/sheets/weather-p4-p5-p7.md P7, Claude's call under the
//! owner's delegation 2026-11-30): the provider's answer as it came, behind
//! a small header of ours, `RPFC`, so a start with no dock shows the last
//! real forecast and a start inside its refresh window asks nothing.
//!
//! What others do: WM-era plug-ins kept their last answer and polled on a
//! fixed timer; browsers and phone apps follow HTTP caching (RFC 9111) and
//! WeatherKit hands each dataset an `expireTime`. Ours keeps the body, not a
//! parsed form, so the card's copy goes through the same checked parser as
//! the network's (one parser, and a parser fix reaches kept files), with
//! the provider's own "good until" (Open-Meteo's is in its body: the
//! current slot's time plus its interval).
//!
//! The header: the magic, a version, the provider, the place (thousandths
//! of a degree), when it came and until when it holds (Unix seconds, UTC),
//! the body's length and CRC-32, and the header's own CRC-32. Read back,
//! the file is hostile input (docs/security.md): anything wrong means it
//! isn't used and the dock is asked; a file torn by a reset fails its CRC
//! (rp-fat's copy-then-swap keeps the old one whole meanwhile).

use crate::settings::Provider;
use crate::store::crc32;

/// The file, at the card's root beside the settings (8.3).
pub const PATH: &str = "RPFC.BIN";
/// The header's first bytes.
pub const MAGIC: &[u8; 4] = b"RPFC";
/// The header's version.
pub const VERSION: u8 = 1;
/// The header's length.
pub const HEAD: usize = 48;
/// The largest body kept, so the card write never holds the loop past a
/// few milliseconds: Open-Meteo's answer is ~3.8 KB (measured 2026-11-23);
/// Tempest's (95 KB whole) comes from the relay cut to the hours and days
/// the image reads, ~15 KB (audit C103, `tools/relay/RpTrim.cs`).
pub const MAX: usize = 32 * 1024;

/// What a kept forecast is: whose, and its times.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Head {
    /// Who answered.
    pub provider: Provider,
    /// The place, thousandths of a degree.
    pub lat: i32,
    /// Longitude, thousandths of a degree.
    pub lon: i32,
    /// When it came (Unix seconds, UTC).
    pub at: i64,
    /// Until when the provider says it holds (Unix seconds, UTC; `at`
    /// when the provider says nothing).
    pub good_until: i64,
    /// The body's length.
    pub len: usize,
    /// The body's CRC-32.
    pub crc: u32,
}

/// Why a file wasn't used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Not an `RPFC` header of this version, or damaged.
    Header,
    /// Another place's or provider's forecast.
    Key,
    /// The body's bytes not its length or checksum.
    Body,
}

const fn provider_byte(p: Provider) -> u8 {
    match p {
        Provider::OpenMeteo => 0,
        Provider::Nws => 1,
        Provider::MetNo => 2,
        Provider::Tempest => 3,
    }
}

const fn provider_of(b: u8) -> Option<Provider> {
    match b {
        0 => Some(Provider::OpenMeteo),
        1 => Some(Provider::Nws),
        2 => Some(Provider::MetNo),
        3 => Some(Provider::Tempest),
        _ => None,
    }
}

/// The header for `body` as `h` describes it (`h.len` and `h.crc` are
/// taken from `body`).
#[must_use]
pub fn head(h: Head, body: &[u8]) -> [u8; HEAD] {
    let mut b = [0u8; HEAD];
    b[..4].copy_from_slice(MAGIC);
    b[4] = VERSION;
    b[5] = provider_byte(h.provider);
    b[8..12].copy_from_slice(&h.lat.to_le_bytes());
    b[12..16].copy_from_slice(&h.lon.to_le_bytes());
    b[16..24].copy_from_slice(&h.at.to_le_bytes());
    b[24..32].copy_from_slice(&h.good_until.to_le_bytes());
    b[32..36].copy_from_slice(&(body.len() as u32).to_le_bytes());
    b[36..40].copy_from_slice(&crc32(body).to_le_bytes());
    let c = crc32(&b[..44]);
    b[44..].copy_from_slice(&c.to_le_bytes());
    b
}

/// Reads a header, whoever's forecast it is.
///
/// # Errors
/// [`Error::Header`]: short, another magic or version, a damaged header,
/// an unknown provider, a length of 0 or over [`MAX`], or "good until"
/// before it came.
pub fn read(b: &[u8]) -> Result<Head, Error> {
    let b = b.get(..HEAD).ok_or(Error::Header)?;
    let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let long = |i: usize| i64::from(word(i)) | i64::from(word(i + 4)) << 32;
    if &b[..4] != MAGIC || b[4] != VERSION || word(44) != crc32(&b[..44]) {
        return Err(Error::Header);
    }
    let provider = provider_of(b[5]).ok_or(Error::Header)?;
    let len = word(32) as usize;
    let (at, good_until) = (long(16), long(24));
    if len == 0 || len > MAX || good_until < at {
        return Err(Error::Header);
    }
    Ok(Head {
        provider,
        lat: word(8) as i32,
        lon: word(12) as i32,
        at,
        good_until,
        len,
        crc: word(36),
    })
}

/// A whole kept file (`file`: the header, then the body) checked as
/// `provider`'s forecast for the place at `lat`/`lon`: its header and the
/// body.
///
/// # Errors
/// As [`read`]; [`Error::Key`] for another place's or provider's;
/// [`Error::Body`] when the body isn't its header's length or checksum.
pub fn check(file: &[u8], provider: Provider, lat: i32, lon: i32) -> Result<(Head, &[u8]), Error> {
    let h = read(file)?;
    if (h.provider, h.lat, h.lon) != (provider, lat, lon) {
        return Err(Error::Key);
    }
    let body = file.get(HEAD..).ok_or(Error::Body)?;
    if body.len() != h.len || crc32(body) != h.crc {
        return Err(Error::Body);
    }
    Ok((h, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &[u8] = br#"{"current":{"time":1764600000,"interval":900}}"#;

    fn h() -> Head {
        Head {
            provider: Provider::OpenMeteo,
            lat: 47_606,
            lon: -122_332,
            at: 1_764_600_100,
            good_until: 1_764_600_900,
            len: 0,
            crc: 0,
        }
    }

    fn file() -> std::vec::Vec<u8> {
        let mut f = head(h(), BODY).to_vec();
        f.extend_from_slice(BODY);
        f
    }

    #[test]
    fn a_kept_forecast_reads_back_as_written() {
        let f = file();
        let (got, body) = check(&f, Provider::OpenMeteo, 47_606, -122_332).unwrap();
        assert_eq!(body, BODY);
        assert_eq!(
            got,
            Head {
                len: BODY.len(),
                crc: crc32(BODY),
                ..h()
            }
        );
        // Times past 2038 and before 1970 hold (i64 both ways).
        let far = Head {
            at: -5,
            good_until: 1 << 40,
            ..h()
        };
        let mut f = head(far, BODY).to_vec();
        f.extend_from_slice(BODY);
        let got = read(&f).unwrap();
        assert_eq!((got.at, got.good_until), (-5, 1 << 40));
    }

    #[test]
    fn another_place_or_provider_is_not_used() {
        let f = file();
        assert_eq!(
            check(&f, Provider::OpenMeteo, 47_607, -122_332),
            Err(Error::Key)
        );
        assert_eq!(
            check(&f, Provider::OpenMeteo, 47_606, -122_331),
            Err(Error::Key)
        );
        assert_eq!(
            check(&f, Provider::Tempest, 47_606, -122_332),
            Err(Error::Key)
        );
    }

    #[test]
    fn every_damaged_byte_and_every_cut_is_refused() {
        // Hostile input (the testing rules: every byte, both ends): one
        // flipped bit anywhere, or a file cut anywhere, is never used.
        let f = file();
        for i in 0..f.len() {
            let mut d = f.clone();
            d[i] ^= 0x10;
            assert!(
                check(&d, Provider::OpenMeteo, 47_606, -122_332).is_err(),
                "a flipped bit at {i} was used"
            );
        }
        for n in 0..f.len() {
            assert!(
                check(&f[..n], Provider::OpenMeteo, 47_606, -122_332).is_err(),
                "cut at {n}"
            );
        }
        // A byte too many is refused as well.
        let mut long = f.clone();
        long.push(0);
        assert_eq!(
            check(&long, Provider::OpenMeteo, 47_606, -122_332),
            Err(Error::Body)
        );
    }

    #[test]
    fn a_header_that_checks_but_says_nonsense_is_refused() {
        // A well-formed header (its CRC right) with values no writer makes:
        // an empty or oversized body, an unknown provider, good-until before
        // it came.
        let mut b = head(h(), BODY);
        let fix = |b: &mut [u8; HEAD]| {
            let c = crc32(&b[..44]);
            b[44..].copy_from_slice(&c.to_le_bytes());
        };
        b[32..36].copy_from_slice(&0u32.to_le_bytes());
        fix(&mut b);
        assert_eq!(read(&b), Err(Error::Header), "empty");
        b[32..36].copy_from_slice(&(MAX as u32 + 1).to_le_bytes());
        fix(&mut b);
        assert_eq!(read(&b), Err(Error::Header), "past MAX");
        b[32..36].copy_from_slice(&(MAX as u32).to_le_bytes());
        fix(&mut b);
        assert!(read(&b).is_ok(), "MAX itself is kept");
        b[5] = 4;
        fix(&mut b);
        assert_eq!(read(&b), Err(Error::Header), "an unknown provider");
        b[5] = 0;
        b[24..32].copy_from_slice(&(h().at - 1).to_le_bytes());
        fix(&mut b);
        assert_eq!(read(&b), Err(Error::Header), "good until before it came");
    }
}
