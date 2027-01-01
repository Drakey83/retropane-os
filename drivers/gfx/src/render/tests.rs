use rp_draw::{Font, Glyph, Image};

use super::*;

const W: u32 = 48;
const H: u32 = 32;

static DOT: Glyph = Glyph {
    w: 2,
    h: 2,
    left: -1,
    top: 2,
    advance: 3,
    cover: &[255, 128, 64, 0],
    sub: 0,
};
static FONT: Font = Font {
    line: 6,
    ascent: 4,
    first: b'.',
    glyphs: &[DOT],
    glow: None,
    glows: false,
    more: None,
};
static ICON: Image = Image {
    w: 2,
    h: 1,
    px: &[0x80FF_0000, 0xFF00_FF00],
};

/// A scene with every command kind, glyphs at the left edge included.
fn scene(f: &mut Frame, tick: u8) {
    use rp_draw::Rect as R;
    f.push(Cmd::HGradient {
        r: R::new(2, 2, 40, 20),
        left: 0x4000_0000,
        right: 0xC0A0_A0A0,
    });
    f.push(Cmd::Outline {
        r: R::new(2, 2, 40, 20),
        color: 0x80FF_FFFF,
    });
    f.push(Cmd::Fill {
        r: R::new(30, 25, 10, 5),
        color: 0xFF00_00FF,
    });
    f.push(Cmd::Image {
        x: 47,
        y: 31,
        img: &ICON,
    });
    f.text(0, 10, &FONT, 0xFFFF_FFFF, b"...");
    // What changes between frames: a small "clock".
    f.push(Cmd::Fill {
        r: R::new(10, 24, 4, 4),
        color: 0xFF00_0000 | u32::from(tick),
    });
}

fn renderer<'a>(px: &'a mut [Argb], plane: &'a mut [u8]) -> CpuRenderer<'a> {
    let layer = Layer::new(px, W, H, W as usize).unwrap();
    CpuRenderer::new(layer, plane, W as usize * 4, PlaneFormat::Argb8888)
}

/// The stepped gradient is `gradient_at`, column for column: every span
/// to 12 and the screen's widths, from every first column and past the
/// end, colours rising, falling and equal in a channel.
#[test]
fn steps_are_gradient_at() {
    let pairs = [
        (0x0000_0000, 0xFFFF_FFFF),
        (0xFFFF_FFFF, 0x0000_0000),
        (0x4000_0000, 0xC0A0_A0A0),
        (0xFF12_80FE, 0x01FE_8012),
        (0x1234_5678, 0x1234_5678),
        (0x80FF_0001, 0x7F00_FF02),
    ];
    for (l, r) in pairs {
        for w in (0..13u32).chain([40, 239, 240, 456, 479, 480, 640]) {
            for first in [0, 1, 2, w / 3, w / 2, w.saturating_sub(2), w, w + 5] {
                let mut g = Gradient::new(l, r, first, w);
                for k in first..first + w + 3 {
                    assert_eq!(
                        g.step(),
                        gradient_at(l, r, k, w),
                        "{l:08X}..{r:08X} column {k} of {w} from {first}"
                    );
                }
            }
        }
    }
}

#[test]
fn gradient_ends_exactly_and_rounds_between() {
    assert_eq!(gradient_at(0x0000_0000, 0xFFFF_FFFF, 0, 5), 0);
    assert_eq!(gradient_at(0x0000_0000, 0xFFFF_FFFF, 4, 5), 0xFFFF_FFFF);
    assert_eq!(gradient_at(0x0000_0000, 0xFFFF_FFFF, 2, 5), 0x8080_8080);
    assert_eq!(gradient_at(0xFF00_0000, 0x0000_0000, 1, 3), 0x8000_0000);
    // One column: the left colour.
    assert_eq!(gradient_at(0x1234_5678, 0xFFFF_FFFF, 0, 1), 0x1234_5678);
}

#[test]
fn a_partial_redraw_matches_a_full_one() {
    // Frame 1: everything. Frame 2: the clock changed, only its rectangle
    // is dirty. The result must equal drawing frame 2's scene in full.
    let (mut a_px, mut a_plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
    let mut a = renderer(&mut a_px, &mut a_plane);
    let mut f = Frame::new();
    scene(&mut f, 1);
    f.damage(rp_draw::Rect::new(0, 0, W as u16, H as u16));
    a.draw(&f);
    f.clear();
    scene(&mut f, 2);
    f.damage(rp_draw::Rect::new(10, 24, 4, 4));
    let drawn = a.draw(&f);
    assert!(
        drawn.cmds < 6,
        "commands away from the dirty rectangle skipped: {drawn:?}"
    );

    let (mut b_px, mut b_plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
    let mut b = renderer(&mut b_px, &mut b_plane);
    f.clear();
    scene(&mut f, 2);
    f.damage(rp_draw::Rect::new(0, 0, W as u16, H as u16));
    b.draw(&f);
    assert_eq!(a.plane(), b.plane());
}

#[test]
fn nothing_outside_the_dirty_rectangles_changes() {
    let (mut px, mut plane) = (
        vec![0x1111_1111; (W * H) as usize],
        vec![0xEE; (W * H * 4) as usize],
    );
    let mut r = renderer(&mut px, &mut plane);
    let mut f = Frame::new();
    scene(&mut f, 3);
    // Cuts through the gradient (rows 20-21) and the fill (rows 25):
    // both are clipped, not skipped.
    let d = rp_draw::Rect::new(32, 20, 6, 6);
    f.damage(d);
    r.draw(&f);
    for y in 0..H {
        for x in 0..W {
            let inside = d.contains_point(x as u16, y as u16);
            let p = r.layer().get(x, y).unwrap();
            if !inside {
                assert_eq!(p, 0x1111_1111, "layer ({x}, {y})");
                let at = (y * W + x) as usize * 4;
                assert_eq!(&r.plane()[at..at + 4], &[0xEE; 4], "plane ({x}, {y})");
            }
        }
    }
}

#[test]
fn commands_draw_what_they_say() {
    let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
    let mut r = renderer(&mut px, &mut plane);
    let mut f = Frame::new();
    scene(&mut f, 9);
    f.damage(rp_draw::Rect::new(0, 0, W as u16, H as u16));
    r.draw(&f);
    let l = r.layer();
    // The fill, solid.
    assert_eq!(l.get(35, 27), Some(0xFF00_00FF));
    // The outline over the gradient's first column at its top left.
    let under = gradient_at(0x4000_0000, 0xC0A0_A0A0, 0, 40);
    assert_eq!(l.get(2, 2), Some(layer::over(0x80FF_FFFF, under)));
    // Inside the panel: the gradient alone.
    assert_eq!(
        l.get(3, 12),
        Some(gradient_at(0x4000_0000, 0xC0A0_A0A0, 1, 40))
    );
    // The image clipped at the corner: only its first pixel lands.
    assert_eq!(l.get(47, 31), Some(0x80FF_0000));
    assert_eq!(l.get(46, 31), Some(0));
    // The first glyph overhangs the left edge (left -1): its second
    // column (cover 128) lands at x 0, row baseline - top = 8.
    // Colour alpha 255: the coverage is the alpha, in the 2700G's 16
    // steps (R914: 128 to 136, step 8).
    let ink = |c: u32| layer::over(c << 24 | 0x00FF_FFFF, 0);
    assert_eq!(l.get(0, 8), Some(ink(136)));
    // The second glyph at pen 3, left -1: x 2..4.
    assert_eq!(l.get(2, 8), Some(ink(255)));
    // Out to the plane as ARGB8888, little-endian.
    let at = (27 * W + 35) as usize * 4;
    assert_eq!(&r.plane()[at..at + 4], &0xFF00_00FFu32.to_le_bytes());
}

#[test]
fn hostile_frames_draw_nothing_wrong() {
    let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
    let mut r = renderer(&mut px, &mut plane);
    let mut f = Frame::new();
    use rp_draw::Rect as R;
    f.push(Cmd::Fill {
        r: R::new(u16::MAX - 2, u16::MAX - 2, 10, 10),
        color: 0xFFFF_FFFF,
    });
    f.push(Cmd::HGradient {
        r: R::new(0, 0, u16::MAX, u16::MAX),
        left: 0,
        right: 0xFFFF_FFFF,
    });
    f.push(Cmd::Outline {
        r: R::new(40, 30, 1, 1),
        color: 0xFFFF_FFFF,
    });
    static SHORT: Image = Image {
        w: 100,
        h: 100,
        px: &[0xFFFF_FFFF; 3],
    };
    f.push(Cmd::Image {
        x: 0,
        y: 0,
        img: &SHORT,
    });
    f.text(u16::MAX, u16::MAX, &FONT, 0xFFFF_FFFF, b"....");
    f.damage(R::new(0, 0, u16::MAX, u16::MAX));
    r.draw(&f);
    // The single-pixel outline is one pixel.
    assert_eq!(r.layer().get(40, 30), Some(0xFFFF_FFFF));
}

#[test]
fn a_store_picture_draws_as_the_same_image_and_a_stale_one_draws_nothing() {
    use rp_draw::pics::Pics;
    let pics = Pics::new(Box::leak(vec![0; 4].into_boxed_slice()), &[(2, 2, 1)]);
    let pic = pics.alloc(ICON.w, ICON.h).unwrap();
    assert!(pics.write(pic, |px| px.copy_from_slice(ICON.px)));
    let missed = core::cell::Cell::new(rp_draw::pics::Misses::default());
    let draw = |c: Cmd, store: Option<&Pics<'static>>| {
        let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
        {
            let mut r = renderer(&mut px, &mut plane);
            if let Some(s) = store {
                r.set_pics(s);
            }
            let mut f = Frame::new();
            f.push(c);
            f.damage(rp_draw::Rect::new(0, 0, W as u16, H as u16));
            r.draw(&f);
            missed.set(r.missed);
        }
        plane
    };
    let want = draw(
        Cmd::Image {
            x: 5,
            y: 3,
            img: &ICON,
        },
        None,
    );
    assert_eq!(draw(Cmd::Pic { x: 5, y: 3, pic }, Some(&pics)), want);
    let blank = draw(
        Cmd::Fill {
            r: rp_draw::Rect::new(0, 0, 0, 0),
            color: 0,
        },
        None,
    );
    assert_eq!(missed.get().n, 0, "a picture drawn isn't missed");
    assert_eq!(draw(Cmd::Pic { x: 5, y: 3, pic }, None), blank, "no store");
    assert_eq!(
        missed.get().last,
        Some((pic, rp_draw::pics::Miss::NoStore)),
        "and says so (R181)"
    );
    pics.free(pic);
    assert_eq!(
        draw(Cmd::Pic { x: 5, y: 3, pic }, Some(&pics)),
        blank,
        "stale"
    );
    assert_eq!(missed.get().last, Some((pic, rp_draw::pics::Miss::Stale)));
}

#[test]
fn a_16_bit_picture_draws_as_its_pixels_widened() {
    // `Cmd::Pic16`: two RGB565 pixels a word, the first in the low half,
    // drawn as the opaque 32-bit picture of the same pixels widened as the
    // 2D engine widens them (each channel's top bits repeated).
    use rp_draw::pics::Pics;
    let pics = Pics::new(
        Box::leak(vec![0; 4 * 2 + 8 * 2].into_boxed_slice()),
        &[(4, 2, 1), (8, 2, 1)],
    );
    let p = |i: usize| (i as u16).wrapping_mul(0x1F3D) ^ 0xA5C3;
    let half = pics.alloc(4, 2).unwrap();
    assert!(pics.write(half, |w| {
        for (i, word) in w.iter_mut().enumerate() {
            *word = u32::from(p(2 * i)) | u32::from(p(2 * i + 1)) << 16;
        }
    }));
    let full = pics.alloc(8, 2).unwrap();
    assert!(pics.write(full, |px| {
        for (i, q) in px.iter_mut().enumerate() {
            *q = from565(p(i));
        }
    }));
    let within = |c: Cmd, (top, rows): (u16, u16)| {
        let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
        {
            let mut r = renderer(&mut px, &mut plane);
            r.set_pics(&pics);
            let mut f = Frame::new();
            f.push(c);
            f.damage(rp_draw::Rect::new(0, top, W as u16, rows));
            r.draw(&f);
            assert_eq!(r.missed.n, 0);
        }
        plane
    };
    let draw = |c: Cmd| within(c, (0, H as u16));
    for (x, y) in [(5, 3), (0, -1)] {
        assert_eq!(
            draw(Cmd::Pic16 { x, y, pic: half }),
            draw(Cmd::Pic { x, y, pic: full }),
            "at ({x}, {y})"
        );
        // a row at a time, as a list draws it: each the picture's own row
        for row in 0..H as u16 {
            assert_eq!(
                within(Cmd::Pic16 { x, y, pic: half }, (row, 1)),
                within(Cmd::Pic { x, y, pic: full }, (row, 1)),
                "row {row} at ({x}, {y})"
            );
        }
    }
    // Black and white widen to the ends (no channel short of 255).
    assert_eq!(from565(0), 0xFF00_0000);
    assert_eq!(from565(0xFFFF), 0xFFFF_FFFF);
}

/// R414: a moving list's rows drawn alone ([`CpuRenderer::draw_moving`]),
/// in a strip at the rows' own screen places, then laid over the window's
/// backdrop, give the frame's own pixels within 2 a channel (the 3D
/// compose's reference; `over` is associative up to its rounding), and
/// nothing outside the window or the strip is touched.
#[test]
fn a_moving_lists_rows_over_the_backdrop_are_the_frames_pixels() {
    use rp_draw::Rect as R;
    // the fill's own contract under test: a translucent fill over the list
    rp_draw::audit_allow_fills();
    // A backdrop with every channel moving (RGB565).
    let back: Vec<u16> = (0..W * H)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u16)
        .collect();
    let mut f = Frame::new();
    f.set_floor(Some((
        R::new(0, 0, W as u16, H as u16),
        0xFF10_2030,
        0xFF30_2010,
    )));
    f.set_floor_picture(true);
    f.damage(R::new(0, 0, W as u16, H as u16));
    // Outside the list: must not be drawn by draw_moving.
    f.push(Cmd::Fill {
        r: R::new(0, 0, W as u16, 4),
        color: 0xFFFF_0000,
    });
    f.push(Cmd::Moving {
        r: R::new(0, 4, W as u16, 24),
        offset: 7,
    });
    scene(&mut f, 9);
    f.push(Cmd::Fill {
        r: R::new(4, 14, 20, 6),
        color: 0x6040_80C0,
    });
    f.push(Cmd::Clip {
        r: rp_draw::NO_CLIP,
    });
    // After the list: not its own.
    f.push(Cmd::Fill {
        r: R::new(0, 28, W as u16, 4),
        color: 0xFF00_FF00,
    });
    let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
    let mut reference = renderer(&mut px, &mut plane);
    reference.set_floor_picture(Some(&back));
    reference.draw(&f);
    // The strip: screen rows 9..21, a buffer 12 rows tall.
    let mut strip = vec![0x1234_5678; (W * 12) as usize];
    let layer = Layer::new(&mut strip, W, 12, W as usize).unwrap().at_row(9);
    let mut rows = CpuRenderer::new(layer, &mut [], 0, PlaneFormat::Argb8888);
    let got = rows.draw_moving(&f, Rect::new(0, 0, W, H));
    assert_eq!(got, Some((R::new(0, 4, W as u16, 24), 7)));
    for y in 9..21 {
        for x in 0..W {
            let mine = rows.layer().get(x, y).unwrap();
            let laid = layer::over(mine, from565(back[(y * W + x) as usize]));
            let want = reference.layer().get(x, y).unwrap();
            for s in [0, 8, 16, 24] {
                let (a, b) = ((laid >> s) & 0xFF, (want >> s) & 0xFF);
                assert!(a.abs_diff(b) <= 2, "({x}, {y}) {laid:08x} vs {want:08x}");
            }
        }
    }
    // A frame without a list draws nothing.
    let mut none = Frame::new();
    scene(&mut none, 1);
    assert_eq!(rows.draw_moving(&none, Rect::new(0, 0, W, H)), None);
}

/// Glass for the streak tests: Aero, corners of two pixels (the outer one
/// clear, as a curve's), a body of 40% grey.
static GLASS_ROWS: [Argb; 64] = [0x6680_8080; 64];
static CORNER: Image = Image {
    w: 2,
    h: 2,
    px: &[0, 0x6680_8080, 0x6680_8080, 0x6680_8080],
};
static AERO: rp_draw::PanelArt = rp_draw::PanelArt {
    radius: 2,
    rows: &GLASS_ROWS,
    top: [0x6680_8080; 2],
    bottom: [0x6680_8080; 2],
    side: 0x6680_8080,
    corners: [&CORNER, &CORNER, &CORNER, &CORNER],
    frost: true,
    xf: rp_draw::Xf::NONE,
};

fn lit(c: Argb, x: u32, y: u32) -> Argb {
    let k = u32::from(rp_draw::frost::Streaks::DARK.at(x as usize, y as usize));
    let ch = |s: u32| {
        let v = (c >> s) & 0xFF;
        v + ((255 - v) * k + 127) / 255
    };
    0xFF00_0000 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

fn close(a: Argb, b: Argb, d: u32) -> bool {
    [0, 8, 16]
        .iter()
        .all(|&s| ((a >> s) & 0xFF).abs_diff((b >> s) & 0xFF) <= d)
}

/// R509: the Weather pages' glass on the page layer, drawn by the CPU,
/// shows over the window's backdrop as the GPU's app windows show theirs:
/// the backdrop lit by the streaks under the glass (inside the corners'
/// curve), the backdrop as it is round it. Then the same on a floor.
#[test]
fn window_glass_on_the_cpu_is_the_backdrop_lit_by_the_streaks_under_it() {
    use rp_draw::Rect as R;
    let back: Vec<Argb> = (0..W * H)
        .map(|i| 0xFF00_0000 | (i.wrapping_mul(2_654_435_761) >> 8) & 0xFF_FFFF)
        .collect();
    let panel = R::new(4, 3, 36, 24);
    let mut f = Frame::new();
    f.damage(R::new(0, 0, W as u16, H as u16));
    f.push(Cmd::Panel {
        r: panel,
        art: &AERO,
        cut: 0,
        left: 0,
    });
    let draw = |streaks: Option<i32>| {
        let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
        let mut r = renderer(&mut px, &mut plane);
        r.set_streaks(streaks);
        r.draw(&f);
        (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .map(|(x, y)| r.layer().get(x, y).unwrap())
            .collect::<Vec<_>>()
    };
    // The page drawn at screen row 9 (its row 0).
    let (plain, streaked) = (draw(None), draw(Some(9)));
    let mut lit_seen = 0;
    for y in 0..H {
        for x in 0..W {
            let i = (y * W + x) as usize;
            let b = back[i];
            let under = plain[i] >> 24 != 0;
            let want = if under {
                layer::over(plain[i], lit(b, x, y + 9))
            } else {
                b
            };
            let got = layer::over(streaked[i], b);
            assert!(close(got, want, 3), "({x}, {y}): {got:08X} want {want:08X}");
            lit_seen += u32::from(under && got != layer::over(plain[i], b));
        }
    }
    assert!(lit_seen > 100, "the streaks showed: {lit_seen} pixels");
    // A corner's clear pixel: the backdrop as it is.
    assert_eq!(streaked[(3 * W + 4) as usize], 0, "outside the curve");

    // On a floor (the 2D-only build's app window): the same, at screen
    // rows, inside the window only.
    let back16: Vec<u16> = (0..W * H)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u16)
        .collect();
    let mut f2 = Frame::new();
    f2.set_floor(Some((
        R::new(0, 16, W as u16, 16),
        0xFF10_2030,
        0xFF10_2030,
    )));
    f2.set_floor_picture(true);
    f2.damage(R::new(0, 0, W as u16, H as u16));
    f2.push(Cmd::Panel {
        r: panel,
        art: &AERO,
        cut: 0,
        left: 0,
    });
    let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
    let mut r = renderer(&mut px, &mut plane);
    r.set_floor_picture(Some(&back16));
    r.draw(&f2);
    for y in 16..26 {
        for x in 6..38 {
            let b = from565(back16[(y * W + x) as usize]);
            let want = layer::over(0x6680_8080, lit(b, x, y));
            let got = r.layer().get(x, y).unwrap();
            assert!(
                close(got, want, 3),
                "floor ({x}, {y}): {got:08X} want {want:08X}"
            );
        }
    }
    // Above the window the panel is over the plain layer: no streaks.
    let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
    let mut none = renderer(&mut px, &mut plane);
    none.draw(&f2);
    for x in 6..38 {
        assert_eq!(
            r.layer().get(x, 8),
            none.layer().get(x, 8),
            "above the window ({x}, 8)"
        );
    }
}

/// R630: the contrast dial reaches the glass panels' art. With the
/// frame's map set, every pixel a panel draws, its fills and its corner
/// pictures, is the undialed pixel through the map (the alpha kept); with
/// none, the art as made.
#[test]
fn the_contrast_dial_maps_a_panels_fills_and_corners() {
    use rp_draw::Rect as R;
    static PLAIN: rp_draw::PanelArt = rp_draw::PanelArt {
        frost: false,
        ..AERO
    };
    const DIAL_STEP: u8 = 9;
    let m = rp_draw::look::from_default(DIAL_STEP, false);
    let draw = |dial: Option<rp_draw::DialKey>| {
        let mut f = Frame::new();
        f.damage(R::new(0, 0, W as u16, H as u16));
        f.push(Cmd::Panel {
            r: R::new(4, 3, 36, 24),
            art: &PLAIN,
            cut: 0,
            left: 0,
        });
        f.set_dial(dial);
        let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
        let mut r = renderer(&mut px, &mut plane);
        r.draw(&f);
        (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .map(|(x, y)| r.layer().get(x, y).unwrap())
            .collect::<Vec<_>>()
    };
    let (made, dialed) = (draw(None), draw(Some((DIAL_STEP, false))));
    let mut seen = 0;
    for (i, (&a, &b)) in made.iter().zip(&dialed).enumerate() {
        assert_eq!(
            b,
            rp_draw::dialed(a, Some(&m)),
            "pixel {i}: {a:08X} -> {b:08X}"
        );
        seen += u32::from(a >> 24 != 0);
    }
    assert!(seen > 500, "the panel drew: {seen} pixels");
    // the corner's drawn pixel too (its first is clear, the curve)
    let corner = (3 * W + 5) as usize;
    assert_eq!(
        dialed[corner],
        rp_draw::dialed(0x6680_8080, Some(&m)),
        "a corner pixel through the map"
    );
    assert_ne!(
        dialed[corner], made[corner],
        "step 9 moves the glass's grey"
    );
}

/// Columns made in runs ([`RUN`]) are the whole row's: a gradient over
/// every kind of floor (plain, streaked, the picture) drawn whole matches
/// it drawn in pieces split off the run grid, wider than two runs.
#[test]
fn columns_in_runs_match_the_whole_row() {
    const WW: u32 = 300;
    const HH: u32 = 6;
    let pic: Vec<u16> = (0..WW * HH)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 16) as u16)
        .collect();
    let draw = |kind: u8, cuts: &[u32]| {
        let mut px = vec![0x8040_2010u32; (WW * HH) as usize];
        {
            let mut plane = vec![0u8; (WW * HH * 4) as usize];
            let layer = Layer::new(&mut px, WW, HH, WW as usize).unwrap();
            let mut r = CpuRenderer::new(layer, &mut plane, WW as usize * 4, PlaneFormat::Argb8888);
            r.set_floor(Some((
                rp_draw::Rect::new(37, 1, 233, 4),
                0xFF10_2030,
                0xFFE0_C0A0,
            )));
            r.streak_floor = kind == 1;
            if kind == 2 {
                r.set_floor_picture(Some(&pic));
                r.floor_is_pic = true;
            }
            let (x0, span) = (5u32, 290u32);
            let mut at = x0;
            for &c in cuts.iter().chain(&[x0 + span]) {
                r.set_columns(
                    Rect::new(at, 0, c - at, HH),
                    (0x7FFF_0000, 0x7F00_00FF, x0, span),
                );
                at = c;
            }
        }
        px
    };
    // the plain floor against the two gradients' own columns
    let whole = draw(0, &[]);
    for y in 1..5 {
        for x in 37..270 {
            let col = Gradient::new(0x7FFF_0000, 0x7F00_00FF, x - 5, 290).step();
            let floor = Gradient::new(0xFF10_2030, 0xFFE0_C0A0, x - 37, 233).step();
            assert_eq!(
                whole[(y * WW + x) as usize],
                layer::over(col, floor),
                "({x}, {y})"
            );
        }
    }
    for kind in 0..3 {
        let whole = draw(kind, &[]);
        assert_ne!(
            whole[(WW + 200) as usize],
            0x8040_2010,
            "drawn (kind {kind})"
        );
        for cuts in [&[77u32][..], &[133, 134], &[6, 200, 261], &[128, 256]] {
            assert_eq!(draw(kind, cuts), whole, "kind {kind}, cut at {cuts:?}");
        }
    }
}

/// R811: a page slid along is the page at rest, its pixels moved: words,
/// pictures and a panel's corners, rims and shading where the whole one's
/// would be, the part left of the screen cut.
#[test]
fn a_page_slid_along_is_the_page_at_rest_moved() {
    use rp_draw::{PanelArt, Rect as R};
    static ROWS: [Argb; 64] = {
        let mut r = [0; 64];
        let mut i = 0;
        while i < 64 {
            r[i] = 0xFF00_0000 | (i as u32 * 0x0003_0201);
            i += 1;
        }
        r
    };
    static ART: PanelArt = PanelArt {
        radius: 2,
        rows: &ROWS,
        top: [0xFFAA_0000, 0xFF00_AA00],
        bottom: [0xFF00_00AA, 0xFF55_5555],
        side: 0xFF12_3456,
        corners: [&ICON, &ICON, &ICON, &ICON],
        frost: false,
        xf: rp_draw::Xf::NONE,
    };
    let draw = |dx: i32| {
        let (mut px, mut plane) = (vec![0; (W * H) as usize], vec![0; (W * H * 4) as usize]);
        let mut f = Frame::new();
        f.push(Cmd::Panel {
            r: R::new(6, 2, 30, 24),
            art: &ART,
            cut: 0,
            left: 0,
        });
        f.push(Cmd::Outline {
            r: R::new(10, 6, 20, 12),
            color: 0xFFFF_FFFF,
        });
        f.push(Cmd::Image {
            x: 20,
            y: 12,
            img: &ICON,
        });
        f.text(12, 12, &FONT, 0xFFFF_FFFF, b"...");
        f.shift_from(0, dx);
        f.damage(R::new(0, 0, W as u16, H as u16));
        renderer(&mut px, &mut plane).draw(&f);
        px
    };
    let rest = draw(0);
    for dx in -47..48i32 {
        let slid = draw(dx);
        for y in 0..H as i32 {
            for x in 0..W as i32 {
                let from = x - dx;
                // (an outline's side off the screen is drawn on its edge)
                if !(0..W as i32).contains(&from) || x == 0 {
                    continue;
                }
                assert_eq!(
                    slid[(y * W as i32 + x) as usize],
                    rest[(y * W as i32 + from) as usize],
                    "{dx}: ({x}, {y})"
                );
            }
        }
    }
}
