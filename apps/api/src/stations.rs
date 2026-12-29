//! A radio station's tile in the colors of its kind of music, where it has
//! no logo: one drawing for Radio's pages and the desktop's widget.

use crate::{Cmd, Frame, Rect, kit};

/// The genres in LegacySync's order (`radio::GENRES`), for a station's
/// colors where it has no sleeve here.
const GENRES: [&[u8]; 16] = [
    b"Pop",
    b"Rock",
    b"News",
    b"Talk",
    b"Dance",
    b"Hip-hop",
    b"Electronic",
    b"Jazz",
    b"Classical",
    b"Country",
    b"Latin",
    b"Oldies",
    b"Ambient",
    b"Lo-fi",
    b"Metal",
    b"Vaporwave",
];

/// Which of the eight tiles `group` has.
#[must_use]
pub fn tile_of(group: &[u8]) -> u32 {
    let k = GENRES
        .iter()
        .position(|g| g.eq_ignore_ascii_case(group))
        .unwrap_or_else(|| {
            // (a place, or another genre: its letters pick)
            group.iter().fold(0usize, |a, &c| {
                a.wrapping_mul(31).wrapping_add(usize::from(c))
            })
        });
    k as u32 % 8
}

/// A station's tile at `r`, each part put on the screen by `on` (the page's
/// scroll, or as it is on the bar).
#[inline(never)]
pub fn tile(f: &mut Frame, r: Rect, group: &[u8], on: &dyn Fn(Rect) -> Option<Rect>) {
    let mix = |t: u32| {
        kit::keep(crate::turn::band(
            crate::turn::PAIRS[tile_of(group) as usize],
            t,
        ))
    };
    for k in 0..8u16 {
        let band = Rect::new(r.x, r.y + k * r.h / 8, r.w, r.h / 8 + 1);
        if let Some(s) = on(band) {
            f.push(Cmd::Tint {
                r: s,
                color: mix(u32::from(k)),
            });
        }
    }
    // the glass's sheen and rim
    if let Some(s) = on(Rect::new(r.x, r.y, r.w, r.h / 3)) {
        f.push(Cmd::Tint {
            r: s,
            color: kit::keep(0x22FF_FFFF),
        });
    }
    if let Some(s) = on(Rect::new(r.x, r.y, r.w, 1)) {
        f.push(Cmd::Tint {
            r: s,
            color: kit::keep(0x80FF_FFFF),
        });
    }
}
