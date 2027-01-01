//! Presses made by a test build itself (`RP_CE_HANDS`, never a kit's): a
//! game played on the X51v with nobody at it, the same way each time.
//!
//! Iterate: an unattended run was a game's own demo, so a game without one
//! (a menu, a map, a loading screen) was seen on the X51v only by its player.

use crate::sys::desk::Input;

/// How long a button is down, and a touch, ms.
const DOWN: u32 = 160;

/// What is to be done in the program at `path`, of all the programs' own:
/// `WOLF3D.EXE=8:13,9:13;Q3CE.EXE=12:13`, so one build plays every game.
#[must_use]
pub fn of<'s>(all: &'s str, path: &[u8]) -> &'s str {
    let name = path.rsplit(|c| matches!(c, b'/' | b'\\')).next();
    let its = all.split(';').filter_map(|p| p.split_once('='));
    let same = |p: &&(&str, &str)| name.is_some_and(|n| n.eq_ignore_ascii_case(p.0.as_bytes()));
    its.into_iter().find(|p| same(&p)).map_or("", |p| p.1)
}

/// The first thing `script` does after `from` ms and by `to`, and when:
/// `<seconds>:<key's number>` or `<seconds>:<x>x<y>` a touch, a comma between.
/// `+<ms>` after a key is how long it is held.
#[must_use]
pub fn next(script: &str, from: u32, to: u32) -> Option<(Input, u32)> {
    let each = |p: &str| {
        let (at, what) = p.split_once(':')?;
        let at = at.parse::<u32>().ok()?.checked_mul(1_000)?;
        let (what, held) = match what.split_once('+') {
            Some((w, ms)) => (w, ms.parse().ok()?),
            None => (what, DOWN),
        };
        let (down, up) = match what.split_once('x') {
            Some((x, y)) => (Input::Pen(x.parse().ok()?, y.parse().ok()?), Input::Up),
            None => {
                let k = what.parse().ok()?;
                (Input::Key(k, true), Input::Key(k, false))
            }
        };
        Some([(down, at), (up, at + held)])
    };
    let all = script.split(',').filter_map(each).flatten();
    all.filter(|e| from < e.1 && e.1 <= to).min_by_key(|e| e.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_program_has_its_own() {
        let all = "A.EXE=1:13;b.exe=2:38,3:13";
        assert_eq!(of(all, b"/CF Card/Games/B/B.exe"), "2:38,3:13");
        assert_eq!(of(all, b"a.exe"), "1:13");
        assert_eq!(of(all, b"\\Games\\c.exe"), "");
    }

    #[test]
    fn each_press_goes_down_and_up_once() {
        let s = "2:13,3:120x40,5:38+900,bad,6:x";
        let (mut at, mut got) = (0, alloc::vec::Vec::new());
        while let Some((i, t)) = next(s, at, 60_000) {
            got.push((i, t));
            at = t;
        }
        let want = [
            (Input::Key(13, true), 2_000),
            (Input::Key(13, false), 2_160),
            (Input::Pen(120, 40), 3_000),
            (Input::Up, 3_160),
            (Input::Key(38, true), 5_000),
            (Input::Key(38, false), 5_900),
        ];
        assert_eq!(got, want);
        assert_eq!(next(s, 0, 1_999), None);
    }
}
