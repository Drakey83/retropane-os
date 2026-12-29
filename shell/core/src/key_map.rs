//! Where the on-screen keyboard has its keys and which arrow goes to one,
//! for the PC's checks (never in an image): a check that keeps its own copy
//! of the places types on the old keyboard the day the keys move (R1140's
//! did, when R1128 gave the keyboard its three sizes).

use rp_app::system::KeySize;
use rp_draw::Rect;

use crate::keyboard::{CAPS, Cap, Keyboard};
use crate::{Key, Shell, Target};

/// The key `c` of `kb` (a line's end: its Done or Next; 8: DEL).
fn find(kb: &Keyboard, c: u8) -> Option<(u8, Rect)> {
    (0..CAPS).find_map(|i| {
        let (cap, r) = kb.cap(i)?;
        let it = match cap {
            Cap::Char(b) => b.eq_ignore_ascii_case(&c),
            Cap::Done => c == b'\n',
            Cap::Delete => c == 8,
            _ => false,
        };
        it.then_some((i, r))
    })
}

/// The arrow that goes from key `i` toward `c`'s, or that it is there.
fn toward(kb: &Keyboard, i: u8, c: u8) -> Option<Way> {
    let (to, r) = find(kb, c)?;
    let (_, at) = kb.cap(i)?;
    Some(if to == i {
        Way::There
    } else if r.y < at.y {
        Way::Go(Key::Up)
    } else if r.y > at.y {
        Way::Go(Key::Down)
    } else if r.x < at.x {
        Way::Go(Key::Left)
    } else {
        Way::Go(Key::Right)
    })
}

/// [`toward`]'s answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// On the key.
    There,
    /// This arrow next.
    Go(Key),
}

fn plain(size: KeySize) -> Keyboard {
    Keyboard {
        size,
        ..Keyboard::default()
    }
}

/// Where a line's keyboard of `size` has the key that types `c` (a line's
/// end: Done).
#[must_use]
pub fn key_at(size: KeySize, c: u8) -> Option<Rect> {
    find(&plain(size), c).map(|k| k.1)
}

/// The keyboard's highest row: a page's own is all above it.
#[must_use]
pub fn top(size: KeySize) -> u16 {
    let kb = plain(size);
    (0..CAPS)
        .filter_map(|i| kb.cap(i))
        .map(|k| k.1.y)
        .min()
        .unwrap_or(0)
}

/// The key the D-pad comes to first.
#[must_use]
pub fn home(size: KeySize) -> Rect {
    let kb = plain(size);
    kb.cap(kb.home()).map_or(Rect::default(), |k| k.1)
}

/// The arrows from the key that types `from` (`None`: the first one) to
/// `to`'s, one at a time to `press`; whether they get there.
pub fn walk(size: KeySize, from: Option<u8>, to: u8, press: &mut dyn FnMut(Key)) -> bool {
    let kb = plain(size);
    let mut at = from.and_then(|c| find(&kb, c)).map_or(kb.home(), |k| k.0);
    for _ in 0..CAPS {
        match toward(&kb, at, to) {
            Some(Way::There) => return true,
            Some(Way::Go(k)) => {
                press(k);
                let Some(next) = kb.beside(at, k) else {
                    return false;
                };
                at = next;
            }
            None => return false,
        }
    }
    false
}

impl Shell {
    /// With the D-pad on the keyboard: the arrow next toward the key that
    /// types `c` on the keyboard that is up. `None`: it isn't there.
    #[must_use]
    pub fn way_to_key(&self, c: u8) -> Option<Way> {
        match self.focus {
            Some(Target::Cap(i)) => toward(&self.kb, i, c),
            _ => None,
        }
    }
}
