//! What is known of single old programs, where one is wrong by itself and
//! would be on Windows Mobile too.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile left such a game to its
//! user, who edited its settings file or turned the pad in their head;
//! Proton keeps a list of games and what each needs. Ours is that list, for
//! what no rule can tell from outside: whether a game drawn sideways turns
//! the pad itself. Everything a rule can tell stays a rule, for every game.

use crate::view::split;

/// Games that draw sideways, the pad at the left, and take the D-pad as if
/// held upright, menus too. Duke Nukem 3D 0.4g: "you must set other values
/// in other modes by yourself" (its readme), and its menus can't be set.
const PAD_NOT_TURNED: [&[u8]; 1] = [b"spvDuke3d.exe"];

/// Whether the program at `path` needs the pad turned for it.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn wants_pad_turned(path: &[u8]) -> bool {
    let name = split(path).1;
    PAD_NOT_TURNED.iter().any(|k| k.eq_ignore_ascii_case(name))
}

/// Button `k` of the D-pad as a hand holding the device with the pad at its
/// left means it; any other as it is.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn pad_turned(k: u8) -> u8 {
    match k {
        // (left, up, right, down)
        0x25..=0x28 => 0x25 + (k - 0x25 + 1) % 4,
        _ => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duke_s_pad_is_turned_and_no_other_game_s() {
        assert!(wants_pad_turned(
            b"/CF Card/Games/Pocket Duke3D/spvDuke3d.exe"
        ));
        assert!(wants_pad_turned(b"SPVDUKE3D.EXE"));
        for no in [&b"/SD Card/Games/spvDuke3d.exe/other.exe"[..], b"", b"/"] {
            assert!(!wants_pad_turned(no));
        }
        // the device's left side is up for that hand, its top the right
        // (as `GXGetDefaultKeys` tells a game that asks)
        assert_eq!(
            [0x25, 0x26, 0x27, 0x28].map(pad_turned),
            [0x26, 0x27, 0x28, 0x25]
        );
        assert_eq!(
            [0x0D, 0x24, 0x29, 0xC1].map(pad_turned),
            [0x0D, 0x24, 0x29, 0xC1]
        );
    }
}
