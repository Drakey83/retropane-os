use std::vec::Vec;

use super::*;

/// The memory, and how many looks at its first word still find it changed.
struct Chip(Vec<u32>, std::cell::Cell<u32>);

impl Memory for Chip {
    fn word(&self, at: usize) -> u32 {
        if at == 0 && self.1.get() > 0 {
            self.1.set(self.1.get() - 1);
            return if self.1.get().is_multiple_of(2) {
                0
            } else {
                !0
            };
        }
        self.0[at / 4]
    }
    fn put(&mut self, at: usize, v: u32) {
        assert!((AT..rp_vram_map::FENCE.at as usize).contains(&at), "{at:x}");
        self.0[at / 4] = v;
    }
}

struct Regs(std::collections::BTreeMap<usize, u32>);

impl RegisterBus for Regs {
    fn read32(&mut self, o: usize) -> u32 {
        // (the scan, always in the blanking)
        if o == dreg::DVLNUM {
            return 643;
        }
        self.0.get(&o).copied().unwrap_or(0)
    }
    fn write32(&mut self, o: usize, v: u32) {
        self.0.insert(o, v);
    }
}

/// A game's picture at 0 and the display on it.
fn frozen(px: impl Fn(usize, usize) -> u16) -> (Regs, Chip) {
    let mut m = Chip(
        std::vec![0; rp_vram_map::SIZE as usize / 4],
        std::cell::Cell::new(0),
    );
    for y in 0..H {
        for x in 0..W {
            m.0[(y * W + x) / 2] |= u32::from(px(x, y)) << (16 * (x % 2));
        }
    }
    let mut r = Regs(Default::default());
    let p = Plane::fullscreen(&X51V_VGA, PixelFormat::Rgb565);
    graphics_set(&mut r, &Plane { offset: 0, ..p }, Layer::SOLO, false);
    (r, m)
}

/// What the player sees at (`x`, `y`), eight bits a color.
fn seen(m: &Chip, x: i32, y: i32) -> [i32; 3] {
    let (px, py) = turned(x, y);
    let v = half(m, AT + 2 * (py as usize * W + px as usize)) as i32;
    [
        (v >> 11) * 255 / 31,
        (v >> 5 & 63) * 255 / 63,
        (v & 31) * 255 / 31,
    ]
}

fn shown(r: &mut Regs) -> usize {
    let (c, a, s) = (
        r.read32(dreg::GSCTRL),
        r.read32(dreg::GSCADR),
        r.read32(dreg::GSADR),
    );
    Plane::decode(c, a, s, rp_vram_map::SIZE as usize)
        .unwrap()
        .offset
}

#[test]
fn the_question_leaves_the_games_picture_alone_and_wait_shows_it_again() {
    let (mut r, mut m) = frozen(|x, y| (x * 7 + y * 13) as u16);
    let (before, regs) = (m.0[..AT / 4].to_vec(), Snapshot::take(&mut r));
    let q = Question::ask(&mut r, &mut m, "Half-Life", true).unwrap();
    assert_eq!(shown(&mut r), AT);
    assert!(m.0[..AT / 4] == before[..], "the game's memory written");
    q.put_away(&mut r);
    assert_eq!(Snapshot::take(&mut r), regs);
    // one that lies where the question goes is left alone
    let p = Plane::fullscreen(&X51V_VGA, PixelFormat::Rgb565);
    graphics_set(&mut r, &Plane { offset: AT, ..p }, Layer::SOLO, false);
    assert!(Question::ask(&mut r, &mut m, "Half-Life", true).is_none());
}

/// A picture still being drawn is waited for, not for ever: then the
/// question comes on a plain dark ground, as with no picture at all.
#[test]
fn a_picture_that_never_holds_still_gives_way_to_a_plain_ground() {
    let corner = |m: &Chip| seen(m, 600, 440);
    let (mut r, mut m) = frozen(|_, _| 0xFFFF);
    m.1.set(3);
    Question::ask(&mut r, &mut m, "Half-Life", false).unwrap();
    assert!(corner(&m)[1] > 110, "it settled: its picture");
    let (mut r, mut m) = frozen(|_, _| 0xFFFF);
    m.1.set(u32::MAX);
    let q = Question::ask(&mut r, &mut m, "Half-Life", false).unwrap();
    let [red, green, blue] = corner(&m);
    assert!(red.max(green).max(blue) < 40, "a plain dark ground");
    assert!(green > 0 && shown(&mut r) == AT);
    q.put_away(&mut r);
    assert_eq!(shown(&mut r), 0);
    r.write32(dreg::GSCADR, 0);
    assert!(Question::ask(&mut r, &mut m, "Half-Life", false).is_some());
}

/// It blurs and the game can still be made out (the question of
/// 2026-12-26), at half its light.
#[test]
fn the_ground_is_the_picture_blurred_at_half_its_light() {
    // the player's left half white, the right half black
    let (mut r, mut m) = frozen(|_, y| if y >= H / 2 { 0xFFFF } else { 0 });
    Question::ask(&mut r, &mut m, "Half-Life", false).unwrap();
    let at = |x| {
        (0..16)
            .map(|k| seen(&m, x + k % 4, 430 + k / 4)[1])
            .sum::<i32>()
            / 16
    };
    assert!((at(40) - 127).abs() <= 3, "{}", at(40));
    assert!(at(600) <= 3, "{}", at(600));
    assert!((at(318) - 64).abs() <= 10, "{}", at(318));
    // 9 pixels of blur: a sixth of the light at one of them past the edge
    let past = at(318 + 9);
    assert!((14..=28).contains(&past), "{past}");
}

#[test]
fn the_keys_take_the_light_and_the_stylus_where_they_are_drawn() {
    let (mut r, mut m) = frozen(|_, _| 0x4208);
    let mut q = Question::ask(&mut r, &mut m, "Half-Life", false).unwrap();
    let blue = |m: &Chip, y| {
        let [r, _, b] = seen(m, 200, y);
        b > r + 60
    };
    assert!(q.waits() && blue(&m, 280) && !blue(&m, 342));
    let first = m.0[AT / 4..CELLS / 4].to_vec();
    q.light(&mut m, false);
    assert!(!q.waits() && !blue(&m, 280) && blue(&m, 342));
    q.light(&mut m, true);
    assert!(m.0[AT / 4..CELLS / 4] == first[..], "not drawn as before");
    let key = |x, y| {
        let (px, py) = turned(x, y);
        key_at(px as u16, py as u16)
    };
    assert_eq!(key(170, 272), Some(true));
    assert_eq!(key(469, 383), Some(false));
    assert_eq!(
        (key(169, 300), key(300, 328), key(300, 271)),
        (None, None, None)
    );
}

/// Ours to lay beside the picture the user picked
/// (`look-c.png`): `RP_QUESTION_IN=<640 x 480 RGB bytes>
/// RP_QUESTION_OUT=<ppm>`.
#[test]
fn the_question_kept_as_a_picture() {
    let var = std::env::var;
    let (Ok(from), Ok(to)) = (var("RP_QUESTION_IN"), var("RP_QUESTION_OUT")) else {
        return;
    };
    let rgb = std::fs::read(from).unwrap();
    let (mut r, mut m) = frozen(|px, py| {
        let at = 3 * (px * H + (H - 1 - py));
        let c = |k: usize, top: u32| (u32::from(rgb[at + k]) * top + 127) / 255;
        (c(0, 31) << 11 | c(1, 63) << 5 | c(2, 31)) as u16
    });
    Question::ask(&mut r, &mut m, "Half-Life", true).unwrap();
    let mut out = b"P6 640 480 255\n".to_vec();
    for y in 0..W as i32 {
        for x in 0..H as i32 {
            out.extend(seen(&m, x, y).map(|v| v as u8));
        }
    }
    std::fs::write(to, out).unwrap();
}

#[test]
fn the_line_about_the_save_is_said_only_where_it_is_known() {
    let (mut r, mut m) = frozen(|_, _| 0x4208);
    let lit = |m: &Chip| {
        (240..400)
            .flat_map(|x| (216..234).map(move |y| (x, y)))
            .filter(|&(x, y)| seen(m, x, y)[1] > 100)
            .count()
    };
    Question::ask(&mut r, &mut m, "Half-Life", false).unwrap();
    assert_eq!(lit(&m), 0);
    let (mut r, mut m) = frozen(|_, _| 0x4208);
    Question::ask(&mut r, &mut m, "Half-Life", true).unwrap();
    assert!(lit(&m) > 200);
}

/// Every word's runs end with its last pixel.
#[test]
fn the_words_are_whole() {
    let all = [&words::STOPPED, &words::SAFE, &words::WAIT, &words::CLOSE];
    for w in all.into_iter().chain(words::NAMES.iter().map(|(_, w)| *w)) {
        let n: usize = w.runs.iter().map(|r| usize::from(r >> 4) + 1).sum();
        assert_eq!(n, usize::from(w.w) * usize::from(w.h));
    }
}
