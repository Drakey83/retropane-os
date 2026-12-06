//! Weather alerts in force for the place shown: the US National Weather
//! Service's active alerts for a point (`api.weather.gov/alerts/active`,
//! GeoJSON), fetched by the dock's relay and read here as untrusted JSON
//! (see [`crate::json`]). The header shows the first alert's name; the
//! alert screen its headline, how severe and until when, and its text.
//! Other countries' services (MeteoAlarm and the rest) come with their
//! readers (R125, weather-flows.md "International").

use super::json::Json;
use super::{Name, fold_into};

/// Longer text kept by value, up to `N` bytes (a headline, an alert's
/// description).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Long<const N: usize> {
    buf: [u8; N],
    n: u16,
}

/// An alert's headline (the service's one line: NWS's run ~120 bytes).
pub const HEADLINE_MAX: usize = 300;
/// An alert's description: NWS's run 500 to ~2,000 bytes (WHAT, WHERE,
/// WHEN, IMPACTS, the precautions). It was cut at 600 while the card could
/// show no more; the card scrolls now (R475), so the words are kept whole
/// up to this. Only the first alert's are kept (the one the alert screen
/// shows; the others are counted under it): one 2,400 bytes is less RAM
/// than three of 600 were.
pub const TEXT_MAX: usize = 2400;

impl<const N: usize> Long<N> {
    /// Empty.
    pub const EMPTY: Self = Self { buf: [0; N], n: 0 };

    /// A source's text folded to printable ASCII ([`Name::from_text`]'s
    /// rules: escapes and Latin letters folded, control bytes dropped,
    /// line breaks a space), cut at `N` bytes.
    #[must_use]
    pub fn from_text(raw: &[u8]) -> Self {
        let mut out = Self::EMPTY;
        out.set_text(raw);
        out
    }

    /// [`Self::from_text`] in place (no copy of `N` bytes on the stack).
    pub fn set_text(&mut self, raw: &[u8]) {
        self.n = fold_into(raw, &mut self.buf) as u16;
    }

    /// The text.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..usize::from(self.n)]
    }
}

impl<const N: usize> core::fmt::Debug for Long<N> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{:?}",
            core::str::from_utf8(self.as_bytes()).unwrap_or("")
        )
    }
}

/// How severe (the CAP scale the services use).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    /// Unknown.
    Unknown,
    /// Minor.
    Minor,
    /// Moderate.
    Moderate,
    /// Severe.
    Severe,
    /// Extreme.
    Extreme,
}

/// One alert.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Alert {
    /// Its name ("Winter Weather Advisory").
    pub event: Name,
    /// The service's one-line headline.
    pub headline: Long<HEADLINE_MAX>,
    /// How severe.
    pub severity: Severity,
    /// Until when (the service's local ISO time, `ends` else `expires`).
    pub until: Name,
}

impl Alert {
    /// None.
    pub const NONE: Self = Self {
        event: Name::EMPTY,
        headline: Long::EMPTY,
        severity: Severity::Unknown,
        until: Name::EMPTY,
    };
}

/// The most alerts kept.
pub const ALERTS_MAX: usize = 3;

/// The NWS answer's alerts into `out`, and the first one's words into
/// `text`: how many (an alert without a name is skipped; a broken answer
/// gives none).
#[must_use]
pub fn from_nws(json: &[u8], out: &mut [Alert; ALERTS_MAX], text: &mut Long<TEXT_MAX>) -> usize {
    *text = Long::EMPTY;
    let mut n = 0;
    let _ = Json::new(json).object(|k, v| {
        if k != b"features" {
            return;
        }
        let _ = v.array(|_, v| {
            if n >= ALERTS_MAX {
                return;
            }
            // Filled in place (an alert is ~2.7 KB: never a copy on the
            // stack), kept only if it has a name.
            let a = &mut out[n];
            *a = Alert::NONE;
            let (mut ends, mut expires) = (Name::EMPTY, Name::EMPTY);
            let _ = v.object(|k, v| {
                if k != b"properties" {
                    return;
                }
                let _ = v.object(|k, v| match k {
                    b"event" => a.event = v.string().map_or(Name::EMPTY, Name::from_text),
                    b"headline" => a.headline.set_text(v.string().unwrap_or(b"")),
                    // The first kept alert's words (the slot filled is
                    // the first while none is kept).
                    b"description" if n == 0 => text.set_text(v.string().unwrap_or(b"")),
                    b"severity" => {
                        a.severity = match v.string() {
                            Some(b"Minor") => Severity::Minor,
                            Some(b"Moderate") => Severity::Moderate,
                            Some(b"Severe") => Severity::Severe,
                            Some(b"Extreme") => Severity::Extreme,
                            _ => Severity::Unknown,
                        };
                    }
                    b"ends" => ends = v.string().map_or(Name::EMPTY, Name::from_text),
                    b"expires" => expires = v.string().map_or(Name::EMPTY, Name::from_text),
                    _ => {}
                });
            });
            a.until = if ends.is_empty() { expires } else { ends };
            if !a.event.is_empty() {
                n += 1;
            }
        });
    });
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &[u8] = include_bytes!("../tests/data/nws-alerts-two.json");

    #[test]
    fn real_alerts_are_read_and_hostile_ones_refused() {
        let mut out = [Alert::NONE; ALERTS_MAX];
        let mut text = Long::EMPTY;
        let n = from_nws(TWO, &mut out, &mut text);
        assert_eq!(n, 2);
        assert_eq!(out[0].event.as_str(), "Winter Weather Advisory");
        assert_eq!(out[0].severity, Severity::Moderate);
        assert_eq!(out[0].until.as_str(), "2026-11-02T11:00:00-07:00");
        assert!(
            out[0]
                .headline
                .as_bytes()
                .starts_with(b"Winter Weather Advisory issued October 31")
        );
        assert!(text.as_bytes().len() > 100);
        assert!(text.as_bytes().iter().all(|b| (0x20..0x7F).contains(b)));
        assert!(
            text.as_bytes().starts_with(b"* WHAT...Snow expected"),
            "the first's words"
        );
        // None in force, not an answer, broken: none.
        assert_eq!(
            from_nws(
                br#"{"type":"FeatureCollection","features":[]}"#,
                &mut out,
                &mut text
            ),
            0
        );
        assert!(text.as_bytes().is_empty());
        assert_eq!(from_nws(b"\xff{", &mut out, &mut text), 0);
        assert_eq!(
            from_nws(
                br#"{"features":[{"properties":{"headline":"no name"}}]}"#,
                &mut out,
                &mut text
            ),
            0
        );
    }
}
