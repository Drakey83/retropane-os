//! A mouse's pointer in a recording ([`event::CURSOR`]): it is on a plane
//! of its own, so no recorded frame holds it.

use crate::event;

/// The pointer's place, and its plane's alpha.
pub type Place = (u16, u16, u8);

/// Moves are said this far apart at least (ms), about a refresh: the last
/// place of all is said too, on a later pass.
const APART: u64 = 16;

/// What the recording was told last (nothing yet: [`Told::NONE`], as each
/// recording begins).
#[derive(Clone, Copy, Debug)]
pub struct Told {
    at: Option<Place>,
    t: u64,
}

impl Told {
    /// Nothing: no pointer.
    pub const NONE: Self = Self { at: None, t: 0 };

    /// The event's bytes if the pointer is news at `t` ms (`None`: it is
    /// off).
    pub fn news(&mut self, t: u64, at: Option<Place>) -> Option<[u8; event::CURSOR_BYTES]> {
        let at = at.filter(|p| p.2 > 0);
        let both = at.is_some() && self.at.is_some();
        if at == self.at || both && t.saturating_sub(self.t) < APART {
            return None;
        }
        *self = Self { at, t };
        let (x, y, alpha) = at.unwrap_or((0, 0, 0));
        let ([a, b], [c, d]) = (x.to_le_bytes(), y.to_le_bytes());
        Some([a, b, c, d, alpha, 0])
    }
}

/// An event's bytes read back; `None`: the pointer is off (or a picture
/// this doesn't know).
#[must_use]
pub fn read(data: &[u8]) -> Option<Place> {
    match *data {
        [a, b, c, d, alpha, 0, ..] if alpha > 0 => Some((
            u16::from_le_bytes([a, b]),
            u16::from_le_bytes([c, d]),
            alpha,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pointer_that_stands_or_is_off_says_nothing() {
        let mut told = Told::NONE;
        assert_eq!(told.news(5, None), None);
        assert!(told.news(10, Some((3, 4, 255))).is_some());
        assert_eq!(told.news(500, Some((3, 4, 255))), None);
        assert!(told.news(501, None).is_some());
        assert_eq!(told.news(900, None), None);
        assert_eq!(told.news(901, Some((3, 4, 0))), None, "faded whole: off");
    }

    #[test]
    fn a_fast_hand_is_said_once_a_refresh_and_where_it_stops() {
        let mut told = Told::NONE;
        let mut says = Vec::new();
        for t in 0..1_000u64 {
            let x = t.min(479) as u16;
            says.extend(told.news(t, Some((x, 639, 255))));
        }
        assert!((29..=32).contains(&says.len()), "{}", says.len());
        assert_eq!(read(says.last().unwrap()), Some((479, 639, 255)));
    }

    #[test]
    fn it_goes_at_once_and_an_unknown_picture_is_none() {
        let mut told = Told::NONE;
        let on = told.news(0, Some((258, 515, 7))).unwrap();
        assert_eq!(on, [2, 1, 3, 2, 7, 0]);
        let off = told.news(1, None).unwrap();
        assert_eq!(read(&off), None);
        assert_eq!(read(&[1, 0, 1, 0, 255, 9]), None);
        assert_eq!(read(&[1, 0]), None);
    }
}
