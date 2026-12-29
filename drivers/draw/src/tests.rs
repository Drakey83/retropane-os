use super::*;

static A: Glyph = Glyph {
    w: 2,
    h: 3,
    left: 0,
    top: 3,
    advance: 4,
    cover: &[255; 6],
    sub: 0,
};
static FONT: Font = Font {
    line: 10,
    ascent: 8,
    first: b'A',
    glyphs: &[A],
    glow: None,
    glows: false,
    more: None,
};

#[test]
fn rect_intersect_and_union() {
    let a = Rect::new(10, 10, 20, 20);
    let b = Rect::new(25, 0, 20, 15);
    assert_eq!(a.intersect(&b), Rect::new(25, 10, 5, 5));
    assert!(a.intersect(&Rect::new(40, 40, 5, 5)).is_empty());
    assert_eq!(a.union(&b), Rect::new(10, 0, 35, 30));
    assert_eq!(Rect::default().union(&a), a);
    assert!(a.contains_point(10, 29) && !a.contains_point(30, 10));
}

#[test]
fn rect_edges_saturate() {
    let r = Rect::new(u16::MAX - 1, 0, 10, 10);
    assert_eq!(r.right(), u16::MAX);
    assert_eq!(r.intersect(&Rect::new(0, 0, 100, 100)), Rect::default());
}

#[test]
fn font_widths_skip_missing_glyphs() {
    assert_eq!(FONT.width(b"AA"), 8);
    assert_eq!(FONT.width(b"A?A\xff"), 8);
    assert!(FONT.glyph(b' ').is_none());
}

#[test]
fn a_full_frame_drops_and_says_so() {
    let mut f = Frame::new();
    for _ in 0..MAX_CMDS {
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 1, 1),
            color: 0,
        });
    }
    assert!(!f.overflowed());
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 1, 1),
        color: 0,
    });
    assert!(f.overflowed());
    assert_eq!(f.cmds().count(), MAX_CMDS);
    f.clear();
    assert!(!f.overflowed() && f.cmds().count() == 0);
}

#[test]
fn what_lies_behind_the_keyboard_takes_no_command() {
    let mut f = Frame::new();
    let fill = |y| Cmd::Fill {
        r: Rect::new(0, y, 9, 9),
        color: 0,
    };
    f.hide_below(Some(392));
    f.push(fill(392));
    f.text(0, 420, &FONT, 0, b"AA");
    assert_eq!(f.cmds().count(), 0);
    // partly over it: kept (the clip cuts it)
    f.push(fill(391));
    f.text(0, 396, &FONT, 0, b"AA");
    assert_eq!(f.cmds().count(), 2);
    f.hide_below(None);
    f.push(fill(392));
    f.hide_below(Some(1));
    f.clear();
    f.push(fill(392));
    assert_eq!(f.cmds().count(), 1, "a new frame takes all");
}

#[test]
fn text_is_stored_and_bounded() {
    let mut f = Frame::new();
    f.text(100, 50, &FONT, 0xFFFF_FFFF, b"AA");
    let c = *f.cmds().next().unwrap();
    let Cmd::Text { text, .. } = c else { panic!() };
    assert_eq!(f.text_of(text), b"AA");
    let b = c.bounds(&f);
    // The line box (8 wide, ascent 8 above the baseline, 10 high) plus 4.
    assert_eq!(b, Rect::new(96, 38, 16, 18));
    // Too much text: dropped, flagged, nothing half-stored.
    let long = [b'A'; MAX_TEXT];
    f.text(0, 20, &FONT, 0, &long);
    assert!(f.overflowed());
    assert_eq!(f.cmds().count(), 1);
}

#[test]
fn dirty_rectangles_merge_when_full() {
    let mut f = Frame::new();
    f.damage(Rect::default());
    assert!(f.dirty().is_empty());
    for i in 0..MAX_DIRTY as u16 {
        f.damage(Rect::new(i * 50, 0, 10, 10));
    }
    // Inside one already: nothing new.
    f.damage(Rect::new(1, 1, 2, 2));
    assert_eq!(f.dirty().len(), MAX_DIRTY);
    // One more: merged into the rectangle it grows least (its neighbour).
    f.damage(Rect::new(352, 0, 10, 10));
    assert_eq!(f.dirty().len(), MAX_DIRTY);
    assert!(f.dirty().contains(&Rect::new(350, 0, 12, 10)));
    // Everything damaged is still covered.
    let all = f.dirty().iter().fold(Rect::default(), |a, r| a.union(r));
    assert_eq!(all, Rect::new(0, 0, 362, 10));
}

/// R532: a full list whose merged pieces add up to more than the one
/// rectangle round them all becomes that rectangle (Calendar's unfolding:
/// eight overlapping pieces of one window, 486,000 pixels copied for a
/// 229,000-pixel change); one whose pieces lie apart is left alone.
#[test]
fn a_full_dirty_list_that_overlaps_itself_folds_to_one() {
    let mut f = Frame::new();
    // Eight tall strips side by side with gaps, then wide bands across
    // them: each band merges into a strip and overlaps the rest.
    for i in 0..MAX_DIRTY as u16 {
        f.damage(Rect::new(i * 60, 100, 40, 400));
    }
    assert_eq!(f.dirty().len(), MAX_DIRTY);
    f.damage(Rect::new(0, 60, 460, 30));
    f.damage(Rect::new(0, 510, 460, 30));
    let listed: u32 = f
        .dirty()
        .iter()
        .map(|r| u32::from(r.w) * u32::from(r.h))
        .sum();
    let round = f.dirty().iter().fold(Rect::default(), |a, r| a.union(r));
    assert_eq!(round, Rect::new(0, 60, 460, 480), "all of it still covered");
    assert!(
        listed <= u32::from(round.w) * u32::from(round.h),
        "never more listed than the rectangle round it: {listed}"
    );
    // Pieces apart stay apart: nothing is gained by joining them.
    let mut f = Frame::new();
    for i in 0..MAX_DIRTY as u16 {
        f.damage(Rect::new(i * 50, 0, 10, 10));
    }
    f.damage(Rect::new(352, 0, 10, 10));
    assert_eq!(f.dirty().len(), MAX_DIRTY);
}

/// K9 (2026-12-15): thin strips that touch, a growing window's edges one
/// refresh after another, join into strips, and a full list merges the
/// two pieces wasting least, never the window round them.
#[test]
fn growing_edges_stay_their_strips_and_a_full_list_merges_its_cheapest_pair() {
    let area = |rs: &[Rect]| {
        rs.iter()
            .map(|r| u32::from(r.w) * u32::from(r.h))
            .sum::<u32>()
    };
    let mut f = Frame::new();
    // a window's left edge growing a column a step, and its foot a few rows
    for k in 0..6u16 {
        f.damage(Rect::new(20 - k, 100 - k, 1, 200 + 2 * k));
        f.damage(Rect::new(20 - k, 300 + 3 * k, 400, 3));
    }
    // (changed: about 1,230 + 7,200 px; the pieces kept apart where a
    // union would draw more than the two, the full list merging its
    // cheapest pair)
    assert!(area(f.dirty()) < 9_000, "{:?}", f.dirty());
    // Corners alone don't count as touching.
    let mut f = Frame::new();
    f.damage(Rect::new(0, 0, 10, 10));
    f.damage(Rect::new(10, 10, 10, 10));
    assert_eq!(f.dirty().len(), 2);
    // Full: the two nearest merge, the far ones stay apart.
    let mut f = Frame::new();
    for i in 0..MAX_DIRTY as u16 {
        f.damage(Rect::new(i * 60, 0, 10, 10));
    }
    f.damage(Rect::new(0, 400, 10, 10));
    assert_eq!(f.dirty().len(), MAX_DIRTY);
    assert!(area(f.dirty()) <= 10 * 10 * 8 + 60 * 10, "{:?}", f.dirty());
}

/// R172: a rectangle that covers ones already listed replaces them, and
/// overlapping ones merge when the union is no bigger than the two: the
/// look switch's row, panel and whole screen are one whole screen, not
/// 1.84 screens drawn.
#[test]
fn dirty_rectangles_never_list_a_pixel_twice_where_avoidable() {
    let area = |rs: &[Rect]| {
        rs.iter()
            .map(|r| u32::from(r.w) * u32::from(r.h))
            .sum::<u32>()
    };
    let mut f = Frame::new();
    f.damage(Rect::new(16, 383, 448, 36));
    f.damage(Rect::new(0, 98, 480, 502));
    f.damage(Rect::new(0, 0, 480, 640));
    assert_eq!(f.dirty(), &[Rect::new(0, 0, 480, 640)]);
    // Two that overlap mostly: one union.
    let mut f = Frame::new();
    f.damage(Rect::new(0, 0, 100, 100));
    f.damage(Rect::new(10, 0, 100, 100));
    assert_eq!(f.dirty(), &[Rect::new(0, 0, 110, 100)]);
    // Two that barely touch at a corner: kept apart (the union would draw
    // far more).
    let mut f = Frame::new();
    f.damage(Rect::new(0, 0, 100, 100));
    f.damage(Rect::new(99, 99, 100, 100));
    assert_eq!(f.dirty().len(), 2);
    // A merge that grows into a third: that one folds in too.
    let mut f = Frame::new();
    f.damage(Rect::new(0, 0, 50, 100));
    f.damage(Rect::new(100, 0, 50, 100));
    f.damage(Rect::new(40, 0, 70, 100));
    assert_eq!(f.dirty(), &[Rect::new(0, 0, 150, 100)]);
    // Every pixel damaged stays covered, and no more pixels listed than
    // the rectangles given, in every order.
    let given = [
        Rect::new(16, 383, 448, 36),
        Rect::new(0, 98, 480, 502),
        Rect::new(0, 0, 480, 640),
        Rect::new(240, 556, 120, 44),
    ];
    for start in 0..given.len() {
        let mut f = Frame::new();
        for k in 0..given.len() {
            f.damage(given[(start + k) % given.len()]);
        }
        for g in &given {
            assert!(
                f.dirty().iter().any(|d| d.intersect(g) == *g) || {
                    // Covered by several together: check pixel by pixel.
                    (g.y..g.y + g.h).all(|y| {
                        (g.x..g.x + g.w).all(|x| {
                            f.dirty().iter().any(|d| {
                                d.intersect(&Rect::new(x, y, 1, 1)) == Rect::new(x, y, 1, 1)
                            })
                        })
                    })
                }
            );
        }
        assert!(area(f.dirty()) <= area(&given));
    }
}

/// A glyph lying wholly left of its pen (the living sky's clouds) is
/// within its text's bounds: bounded by the line box alone, a cloud whose
/// pen passed the sky's right edge was skipped while still on screen
/// (run, 2026-11-01).
#[test]
fn text_bounds_hold_a_glyph_left_of_its_pen() {
    static COVER: [u8; 40 * 10] = [255; 40 * 10];
    static GLYPHS: [Glyph; 1] = [Glyph {
        w: 40,
        h: 10,
        left: -40,
        top: 0,
        advance: 0,
        cover: &COVER,
        sub: 0,
    }];
    static CLOUD: Font = Font {
        line: 10,
        ascent: 0,
        first: b'A',
        glyphs: &GLYPHS,
        glow: None,
        glows: false,
        more: None,
    };
    let mut f = Frame::new();
    f.text(300, 100, &CLOUD, 0xFFFF_FFFF, b"A");
    let b = f.cmds().next().unwrap().bounds(&f);
    assert!(b.x <= 260 && b.x + b.w >= 300, "{b:?}");
    assert!(b.y <= 100 && b.y + b.h >= 110, "{b:?}");
    // A dirty area left of the pen still meets it.
    assert!(!Rect::new(250, 90, 30, 30).intersect(&b).is_empty());
}

/// R414: taking the moving list out drops its own commands (only those),
/// keeps the `Moving` as a clip, cuts its window out of the damage, and
/// leaves a frame without one untouched.
#[test]
fn taking_the_moving_list_out_leaves_the_rest() {
    let mut f = Frame::new();
    let win = Rect::new(0, 100, 480, 300);
    f.damage(Rect::new(0, 50, 480, 500));
    f.damage(Rect::new(0, 600, 100, 10));
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 100),
        color: 1,
    });
    f.push(Cmd::Moving { r: win, offset: 33 });
    f.push(Cmd::Fill {
        r: Rect::new(0, 120, 480, 50),
        color: 2,
    });
    f.text(10, 140, &FONT, 3, b"A");
    f.push(Cmd::Clip { r: NO_CLIP });
    f.push(Cmd::Fill {
        r: Rect::new(0, 420, 480, 50),
        color: 4,
    });
    let before = f.cmds().count();
    assert_eq!(f.take_moving(), Some((win, 33)));
    assert_eq!(f.cmds().count(), before - 2);
    let colours: Vec<Argb> = f
        .cmds()
        .filter_map(|c| match *c {
            Cmd::Fill { color, .. } => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(colours, [1, 4]);
    let mut d: Vec<Rect> = f.dirty().to_vec();
    d.sort_by_key(|r| (r.y, r.x));
    assert_eq!(
        d,
        [
            Rect::new(0, 50, 480, 50),
            Rect::new(0, 400, 480, 150),
            Rect::new(0, 600, 100, 10)
        ]
    );
    assert!(f.dirty().iter().all(|r| r.intersect(&win).is_empty()));
    // Nothing to take: nothing changes.
    let mut g = Frame::new();
    g.damage(win);
    g.push(Cmd::Fill { r: win, color: 9 });
    assert_eq!(g.take_moving(), None);
    assert_eq!((g.cmds().count(), g.dirty()), (1, &[win][..]));
}

/// R487: `tint` is one command over what is there, its colours mapped
/// as a fill's, and a translucent fill over a panel is caught.
#[test]
fn tint_is_one_command_and_the_guard_finds_a_fill_through_a_panel() {
    let r = Rect::new(10, 20, 31, 22);
    let mut f = Frame::new();
    f.tint(r, 0x5800_0000);
    assert_eq!(f.cmds().count(), 1);
    assert!(matches!(f.cmds().next(), Some(Cmd::Tint { r: t, color: 0x5800_0000 }) if *t == r));
    assert_eq!(f.cmds().next().map(|c| c.bounds(&f)), Some(r));
    f.map_colors_from(0, |c, _| c | 0xFF);
    assert!(matches!(
        f.cmds().next(),
        Some(Cmd::Tint {
            color: 0x5800_00FF,
            ..
        })
    ));
}

/// The pick B (R487, 2026-12-25): a see-through fill over a pane is laid on
/// its glass, by the 40th pane as by the first (a keyboard has more than the
/// 32 the old guard knew), where it shows there; one off the glass, an
/// opaque one, a clear one and a gradient stay.
#[test]
fn a_fill_over_a_pane_is_laid_on_its_glass() {
    let art = &CUT_ART;
    let mut f = Frame::new();
    for k in 0..40u16 {
        let r = Rect::new((k % 8) * 60, (k / 8) * 60, 50, 50);
        f.push(Cmd::Panel {
            r,
            art,
            cut: 0,
            left: 0,
        });
    }
    let fill = |x, y, color| Cmd::Fill {
        r: Rect::new(x, y, 20, 1),
        color,
    };
    f.push(fill(430, 250, 0x4C00_0000)); // on the last pane
    f.push(fill(40, 10, 0x4C00_0000)); // half on the first
    f.push(fill(10, 400, 0x4C00_0000)); // off every one
    f.push(fill(10, 10, 0xF000_0000 | 0x0D00_0000));
    f.push(fill(10, 10, CLEAR));
    f.push(Cmd::Clip {
        r: Rect::new(50, 0, 10, 60),
    });
    f.push(fill(40, 10, 0x4C00_0000)); // shown only beside the pane
    f.push(Cmd::HGradient {
        r: Rect::new(60, 0, 20, 20),
        left: 0x4C00_0000,
        right: 0,
    });
    assert!(f.fill_through_panel().is_some());
    assert_eq!(f.tint_the_glass(), 2);
    let tinted: Vec<bool> = f
        .cmds()
        .skip(40)
        .map(|c| matches!(c, Cmd::Tint { .. }))
        .collect();
    assert_eq!(
        tinted,
        [true, true, false, false, false, false, false, false]
    );
    assert_eq!(f.tint_the_glass(), 0, "once");
}

/// A coverage picture turns with the look as lettering does (R1103: Songs'
/// letters stayed white on the light glass).
#[test]
fn a_coverage_picture_is_mapped_as_text() {
    let mut f = Frame::new();
    let pic = pics::Pic::of_record([1; 8]);
    let (x, y, color) = (1, 2, 0xFFF0_F2F4);
    f.push(Cmd::Cover { x, y, pic, color });
    f.map_colors(|c, text| if text { 0xFF00_0000 } else { c });
    assert!(matches!(
        f.cmds().next(),
        Some(Cmd::Cover {
            color: 0xFF00_0000,
            ..
        })
    ));
}

/// R1147: a word on the lit panel is kept; one beside it, and one on a
/// panel laid over it since, are not. What lies on a mark kept with the
/// panel (a badge) is kept too; on a cover larger than the panel, not.
#[test]
fn only_the_words_on_a_lit_panel_are_kept() {
    static LIT: PanelArt = PanelArt {
        radius: 8,
        rows: &[0xFF12_3456; 64],
        top: [0; 2],
        bottom: [0; 2],
        side: 0,
        corners: [&DOT, &DOT, &DOT, &DOT],
        frost: false,
        xf: Xf::NONE,
    };
    static OTHER: PanelArt = PanelArt {
        rows: &[0xFF65_4321; 64],
        ..LIT
    };
    static DOT: Image = Image {
        w: 1,
        h: 1,
        px: &[0],
    };
    let mut f = Frame::new();
    let mark = |f: &mut Frame, x| f.tint(Rect::new(x, 20, 4, 4), 1);
    let panel = |f: &mut Frame, x, art| {
        f.push(Cmd::Panel {
            r: Rect::new(x, 10, 100, 40),
            art,
            cut: 0,
            left: 0,
        });
    };
    panel(&mut f, 0, &LIT);
    mark(&mut f, 50);
    mark(&mut f, 150);
    panel(&mut f, 40, &OTHER);
    mark(&mut f, 60);
    f.keep_on(0, |a| core::ptr::eq(a.rows, LIT.rows), |_| 2);
    let got: Vec<Argb> = f
        .cmds()
        .filter_map(|c| match c {
            Cmd::Tint { color, .. } => Some(*color),
            _ => None,
        })
        .collect();
    assert_eq!(got, [2, 1, 1]);

    let tints = |w: u16| {
        let mut f = Frame::new();
        panel(&mut f, 0, &LIT);
        f.tint(Rect::new(4, 14, w, 30), 0x9000_0000);
        f.tint(Rect::new(10, 20, 4, 4), 0xFF00_0001);
        f.keep_on(
            0,
            |a| core::ptr::eq(a.rows, LIT.rows),
            |c| (c & 0xF0FF_FFFF) | 0x0D00_0000,
        );
        let got: Vec<Argb> = f
            .cmds()
            .filter_map(|c| match c {
                Cmd::Tint { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        got
    };
    let kept = [0x9000_0000 | 0x0D00_0000, 0xF000_0001 | 0x0D00_0000];
    assert_eq!(tints(40), kept, "a badge's word");
    assert_eq!(tints(120), [0x9000_0000, 0xFF00_0001], "a cover's");
}

/// R756: the fill guard counts only what a command can touch, its rect
/// cut by its clip: a fill in one window over what another window hid is
/// over nothing; in the same window it is caught.
#[test]
fn the_fill_guard_counts_what_each_clip_lets_be_drawn() {
    let below = Rect::new(0, 400, 480, 240);
    let window = Rect::new(0, 0, 480, 400);
    let mut f = Frame::new();
    f.push(Cmd::Clip { r: below });
    // drawn in the lower window, partly where the fill will be (clipped off)
    f.push(Cmd::Fill {
        r: Rect::new(20, 100, 40, 400),
        color: 0xFF11_2233,
    });
    f.push(Cmd::Clip { r: window });
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 640),
        color: 0x5800_0000,
    });
    assert_eq!(f.fill_over_drawn(), None);
    // the same, both in one window: caught
    let mut g = Frame::new();
    g.push(Cmd::Fill {
        r: Rect::new(20, 100, 40, 400),
        color: 0xFF11_2233,
    });
    g.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 640),
        color: 0x5800_0000,
    });
    assert!(g.fill_over_drawn().is_some());
    audit_allow_fills();
}

/// A word is under a fill where its ink is, not its line box and margin: a
/// key's letter just inside the keyboard isn't under the page above it.
#[test]
fn the_fill_guard_takes_a_word_by_its_ink() {
    let word = |page_ends: u16| {
        let mut f = Frame::new();
        f.text(20, 100, &FONT, 0xFFFF_FFFF, b"A");
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 480, page_ends),
            color: 0x5800_0000,
        });
        let word = f.cmds().next().unwrap().bounds(&f);
        let found = f.fill_over_drawn().is_some();
        (word, found)
    };
    let top = FONT.ink(b"A").unwrap().2;
    let ink_top = (100 + top) as u16;
    assert!(word(1).0.y < ink_top, "the box reaches past the ink");
    assert!(!word(ink_top).1, "the page ends where the ink begins");
    assert!(word(ink_top + 1).1, "one row of ink under it");
    audit_allow_fills();
}

static CUT_CORNER: Image = Image {
    w: 6,
    h: 6,
    px: &[0x8011_2233; 36],
};
static CUT_ROWS: [Argb; 64] = {
    let mut r = [0; 64];
    let mut i = 0;
    while i < 64 {
        r[i] = 0x6000_0000 | ((i as u32) * 0x0004_0302);
        i += 1;
    }
    r
};
static CUT_ART: PanelArt = PanelArt {
    radius: 6,
    rows: &CUT_ROWS,
    top: [0xFFAA_0000, 0xFF00_AA00],
    bottom: [0xFF00_00AA, 0xFF55_5555],
    side: 0xFF12_3456,
    corners: [&CUT_CORNER, &CUT_CORNER, &CUT_CORNER, &CUT_CORNER],
    frost: true,
    xf: crate::Xf::NONE,
};

/// Each screen row's pixels across a panel's width, as its fills paint
/// them (the last fill over a pixel wins), from `y0` for `h` rows.
fn painted(r: Rect, cut: u16, y0: u16, h: u16) -> std::vec::Vec<std::vec::Vec<Argb>> {
    let mut px = std::vec![std::vec![1u32; usize::from(r.w)]; usize::from(h)];
    panel_cmds(r, &CUT_ART, cut, 0, |c| {
        if let Cmd::Fill { r: f, color } = c {
            for y in f.y..f.y + f.h {
                for x in f.x..f.x + f.w {
                    if y >= y0 && y < y0 + h && x >= r.x && x < r.x + r.w {
                        px[usize::from(y - y0)][usize::from(x - r.x)] = color;
                    }
                }
            }
        }
    });
    px
}

/// R540 (the photo: half of Settings gone while scrolled): a tall card
/// scrolled up past the screen's top is drawn cut, each row it shows
/// exactly the whole card's row there (its shading stretched over the
/// whole card, its side rims and bottom), never left out; its top corners,
/// off the screen, not drawn.
#[test]
fn a_panel_cut_by_the_screen_s_top_shows_the_whole_panel_s_rows() {
    // The whole card 300 rows tall at row 200; the same card scrolled 320
    // up: its top 120 rows above the screen, 180 on it.
    let whole = Rect::new(20, 200, 400, 300);
    let cut = Rect::new(20, 0, 400, 180);
    assert_eq!(painted(cut, 120, 0, 180), painted(whole, 0, 320, 180));
    // Every cut from none to all but the bottom band.
    for c in [1u16, 5, 6, 7, 150, 287] {
        let shown = Rect::new(20, 0, 400, 300 - c);
        assert_eq!(
            painted(shown, c, 0, 300 - c),
            painted(whole, 0, 200 + c, 300 - c),
            "cut {c}"
        );
    }
    // The corners: all four whole, the bottom two cut.
    let corners = |r: Rect, cut: u16| {
        let mut n = 0;
        panel_cmds(r, &CUT_ART, cut, 0, |c| {
            n += usize::from(matches!(c, Cmd::Image { .. }))
        });
        n
    };
    assert_eq!(corners(whole, 0), 4);
    assert_eq!(corners(cut, 120), 2);
    // Nothing above the screen's row 0 asked for, none past its bottom.
    panel_cmds(cut, &CUT_ART, 120, 0, |c| {
        if let Cmd::Fill { r, .. } = c {
            assert!(r.y + r.h <= 180, "{r:?}");
        }
    });
}

/// R565: a glyph moved by quarter pixels is its cover's columns mixed,
/// one column wider; quarter 0 is the cover itself.
#[test]
fn a_glyph_moved_by_quarters_mixes_its_neighbours() {
    static COVER: [u8; 6] = [0, 200, 100, 40, 0, 255];
    let g = |sub: u8| Glyph {
        w: 3 + u8::from(sub > 0),
        h: 2,
        left: 0,
        top: 0,
        advance: 0,
        cover: &COVER,
        sub,
    };
    let row = |sub: u8, y: usize| {
        let mut r = [9u8; 8];
        assert!(g(sub).row_into(y, &mut r));
        r
    };
    assert_eq!(row(0, 0)[..3], [0, 200, 100]);
    assert_eq!(row(0, 1)[..3], [40, 0, 255]);
    // A half: each column the mean of itself and the one on its left.
    assert_eq!(row(2, 0)[..4], [0, 100, 150, 50]);
    // A quarter and three quarters: weights 3:1 and 1:3, rounded.
    assert_eq!(row(1, 1)[..4], [30, 10, 191, 64]);
    assert_eq!(row(3, 1)[..4], [10, 30, 64, 191]);
    // A short row or one past the glyph: refused, nothing read.
    assert!(!g(1).row_into(0, &mut [0u8; 3]));
    assert!(!g(1).row_into(2, &mut [0u8; 8]));
}

/// R630: a colour through the dial's map: each channel mapped, the alpha
/// kept, a clear pixel left clear, and no map the colour as it is.
#[test]
fn dialed_maps_each_channel_and_keeps_alpha_and_clear() {
    let mut m = [0u8; 256];
    for (i, v) in m.iter_mut().enumerate() {
        *v = (i as u8).wrapping_add(1);
    }
    assert_eq!(dialed(0x8010_2030, Some(&m)), 0x8011_2131);
    assert_eq!(
        dialed(0xFFFF_FFFF, Some(&m)),
        0xFF00_0000,
        "each channel wraps by the map"
    );
    assert_eq!(dialed(CLEAR, Some(&m)), CLEAR);
    assert_eq!(dialed(0x0012_3456, Some(&m)), 0x0012_3456, "clear by alpha");
    assert_eq!(dialed(0x8010_2030, None), 0x8010_2030);
    let mut f = Frame::new();
    assert_eq!(f.dial(), None);
    f.set_dial(Some((9, false)));
    f.clear();
    assert_eq!(
        f.dial(),
        Some((9, false)),
        "kept across frames until set again"
    );
    // a renderer's map: made when the setting changes, and only then
    let mut d = DialMap::NONE;
    assert!(!d.follow(None));
    assert_eq!(d.map(), None);
    assert!(d.follow(Some((9, false))));
    assert_eq!(d.map(), Some(&look::from_default(9, false)));
    assert!(!d.follow(Some((9, false))));
    assert!(d.follow(None));
    assert_eq!(d.map(), None);
}

#[test]
fn a_words_glow_is_its_own_glyphs_round_it_inside_its_bounds() {
    static GLOWING: Font = Font {
        line: 10,
        ascent: 8,
        first: b'A',
        glyphs: &[A],
        glow: None,
        glows: true,
        more: None,
    };
    // a plain font, or a clear word: none
    assert_eq!(glow_ring(&FONT, 0xFFFF_FFFF, b"AA"), None);
    assert_eq!(glow_ring(&GLOWING, 0x00FF_FFFF, b"AA"), None);
    // dark and faint under a light word, light under a dark one
    let c = glow_ring(&GLOWING, 0xFFFF_FFFF, b"AA").unwrap();
    assert_eq!(c & 0x00FF_FFFF, 0);
    assert_eq!(c >> 24, 0xFF, "the mask carries the alpha");
    // the mask: strongest beside a stroke, faint 2 px out, none beyond,
    // and every row the glyph's width plus the pad each side
    let g = GLOWING.glyph(b'A').unwrap();
    let pad = usize::from(GLOW_PAD);
    let (gw, gh) = (usize::from(g.w) + 2 * pad, usize::from(g.h) + 2 * pad);
    let mut row = [0u8; 256];
    let mut rows = 0;
    while g.glow_row(rows, &mut row) {
        assert!(row[..gw].iter().all(|&a| a < 255), "never opaque");
        rows += 1;
    }
    assert_eq!(rows, gh);
    assert!(!g.glow_row(0, &mut [0u8; 2]), "a short row is refused");
    let c = glow_ring(&GLOWING, 0xFF10_1010, b"AA").unwrap();
    assert_eq!(c & 0x00FF_FFFF, 0x00FF_FFFF);
    // every stroke inside the word's bounds (its damage is unchanged)
    let (l, r, top, bot) = GLOWING.ink(b"AA").unwrap();
    let mut f = Frame::new();
    f.text(50, 40, &GLOWING, 0xFFFF_FFFF, b"AA");
    let bounds = f.cmds().next().unwrap().bounds(&f);
    for &(dx, dy, _) in &GLOW_RING {
        let x0 = 50 + l + i32::from(dx);
        let y0 = 40 + top + i32::from(dy);
        let ink = Rect::new(x0 as u16, y0 as u16, (r - l) as u16, (bot - top) as u16);
        assert_eq!(ink.intersect(&bounds), ink, "{dx},{dy} outside {bounds:?}");
        assert!(dx.abs() <= 3 && dy.abs() <= 3, "the glow fades within 3 px");
    }
    // the weights fall with distance: a shadow, not an outline
    for w in GLOW_RING.windows(2) {
        let d = |(x, y, _): (i8, i8, u8)| i32::from(x).pow(2) + i32::from(y).pow(2);
        assert!(d(w[0]) <= d(w[1]) && w[0].2 >= w[1].2, "{w:?}");
    }
}

#[test]
fn glow_words_swaps_to_the_twin_unless_skipped_and_adds_nothing() {
    static TWIN: Font = Font {
        line: 10,
        ascent: 8,
        first: b'A',
        glyphs: &[A],
        glow: None,
        glows: true,
        more: None,
    };
    static PLAIN: Font = Font {
        line: 10,
        ascent: 8,
        first: b'A',
        glyphs: &[A],
        glow: Some(&TWIN),
        glows: false,
        more: None,
    };
    let mut f = Frame::new();
    f.text(0, 20, &PLAIN, 0xFFFF_FFFF, b"A");
    let start = f.len();
    f.text(0, 40, &PLAIN, 0xFFFF_FFFF, b"A");
    f.text(0, 60, &PLAIN, 0x4000_0000, b"A");
    f.text(0, 80, &PLAIN, 0xFF12_3456, b"A");
    f.glow_words(start, |_, c| c == 0xFF12_3456);
    let glows: std::vec::Vec<bool> = f
        .cmds()
        .map(|c| matches!(*c, Cmd::Text { font, .. } if font.glows))
        .collect();
    assert_eq!(
        glows,
        [false, true, false, false],
        "before start, faint, skipped"
    );
    assert_eq!(f.len(), 4);
    // a word on the bare wallpaper: once more over itself, glowing words
    // from the start only
    f.glow_twice(0);
    assert_eq!(f.len(), 5);
    let Some(Cmd::Text { baseline, font, .. }) = f.cmds().last() else {
        panic!("a word");
    };
    assert!(*baseline == 40 && font.glows);
}

#[test]
fn an_exact_allocation_takes_only_a_slot_of_its_size() {
    use crate::pics::Pics;
    const CLASSES: [(u16, u16, u8); 2] = [(8, 8, 1), (16, 16, 1)];
    let pics = Pics::new(
        std::boxed::Box::leak(std::vec![0; Pics::words(&CLASSES)].into_boxed_slice()),
        &CLASSES,
    );
    // no 12 x 12 slot: none, the 16's left for others
    assert!(pics.alloc_exact(12, 12).is_none());
    assert_eq!(pics.used(), 0);
    let a = pics.alloc_exact(16, 16).expect("its own size");
    assert!(pics.alloc_exact(16, 16).is_none(), "one of them");
    pics.free(a);
    // a plain allocation still takes the next size up
    assert!(pics.alloc(12, 12).is_some());
}

/// R813: one long panel behind a list keeps its rows' keys as its top
/// scrolls past the screen's, so no row is drawn again (Music's Songs drew
/// its whole window every frame); a panel really taller, lower or of other
/// art still changes them.
#[test]
fn a_long_panel_past_the_top_keeps_its_rows() {
    let win = Rect::new(0, 100, 480, 200);
    let keys = |offset: i32, top: i32, h: u16| {
        let mut f = Frame::new();
        f.push(Cmd::Moving { r: win, offset });
        let y = 100 + top - offset;
        let cut = (-y).max(0) as u16;
        f.push(Cmd::Panel {
            r: Rect::new(16, y.max(0) as u16, 400, h - cut),
            art: &CUT_ART,
            cut,
            left: 0,
        });
        let mut w = [0u32; 400];
        changes::content_keys(&f, offset, &mut w).expect("a list");
        w
    };
    // content rows 40..200 of the window at 160, then 20, 40, 300 further
    let a = keys(160, 10, 4_000);
    for by in [20usize, 40, 150] {
        let b = keys(160 + by as i32, 10, 4_000);
        assert_eq!(a[2 * by..], b[..400 - 2 * by], "{by} rows on");
    }
    assert_ne!(keys(400, 10, 4_000), keys(400, 10, 4_001));
    assert_ne!(keys(400, 10, 4_000), keys(400, 11, 4_000));
}

/// A letter kept in 16 steps, two pixels a byte, its rows run on: every row
/// is the byte-a-pixel glyph's through [`step16`], its glow the same shape,
/// and one cut short is refused, never read past.
#[test]
fn a_letter_of_two_pixels_a_byte_reads_as_its_own_steps() {
    for (w, h) in [(1u8, 1u8), (3, 5), (7, 4), (8, 3), (11, 13)] {
        let n = usize::from(w) * usize::from(h);
        let full: std::vec::Vec<u8> = (0..n).map(|i| (i * 73 + 29) as u8).collect();
        let half: std::vec::Vec<u8> = full
            .chunks(2)
            .map(|p| ((step16(p[0]) / 17) << 4) | p.get(1).map_or(0, |&c| step16(c) / 17))
            .collect();
        let steps: std::vec::Vec<u8> = full.iter().map(|&c| step16(c)).collect();
        let g = |cover: std::vec::Vec<u8>, sub| Glyph {
            w,
            h,
            left: 0,
            top: 0,
            advance: w,
            cover: std::boxed::Box::leak(cover.into_boxed_slice()),
            sub,
        };
        let short = g(half[..half.len() - 1].to_vec(), HALF);
        let (a, b) = (g(half, HALF), g(steps, 0));
        assert!(a.whole() && b.whole() && !short.whole());
        let (mut x, mut y) = ([0u8; 64], [0u8; 64]);
        for r in 0..usize::from(h) {
            assert!(a.row_into(r, &mut x) && b.row_into(r, &mut y));
            assert_eq!(x, y, "{w} x {h}, row {r}");
            assert!(!short.row_into(r, &mut x));
        }
        assert!(!a.row_into(usize::from(h), &mut x));
        let mut r = 0;
        while a.glow_row(r, &mut x) {
            assert!(b.glow_row(r, &mut y));
            assert_eq!(x, y, "{w} x {h}, glow row {r}");
            r += 1;
        }
        assert_eq!(r, usize::from(h) + 2 * usize::from(GLOW_PAD));
    }
}

/// [`char_at`] reads what Rust's own decoder reads, and any bytes at all
/// are walked to their end, a step of one to four bytes at a time.
#[test]
fn characters_read_as_utf_8_and_any_bytes_end() {
    for c in (1..=0x7F).chain(0xA0..=0x2FFF).chain(0x1_F600..0x1_F610) {
        let c = char::from_u32(c).unwrap();
        let mut b = [0u8; 4];
        let t = c.encode_utf8(&mut b).as_bytes();
        assert_eq!(char_at(t), (u32::from(c), t.len()));
        // cut short: no letter, and nothing past its end
        for n in 1..t.len() {
            assert_eq!(char_at(&t[..n]), (0, n));
        }
    }
    assert_eq!(char_at(&[]), (0, 0));
    assert_eq!(char_at(&[0x80]), (0x80, 1), "the fonts' middle dot");
    assert_eq!(char_at(&[0xE0, 0x80, 0x80]), (0, 3), "an overlong one");
    let mut seed = 0x1234_5678u32;
    for _ in 0..20_000 {
        let mut t = [0u8; 9];
        for b in &mut t {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (seed >> 24) as u8;
        }
        let mut at = 0;
        while at < t.len() {
            let n = char_at(&t[at..]).1;
            assert!((1..=4).contains(&n) && at + n <= t.len());
            at += n;
        }
    }
}

/// A letter past ASCII is its plain letter with its own part on it, one
/// box round both; a font without them takes a byte a glyph as before.
#[test]
fn an_accented_letter_is_its_plain_one_with_its_accent() {
    static O: [Glyph; 1] = [Glyph {
        w: 3,
        h: 2,
        left: 1,
        top: 2,
        advance: 5,
        cover: &[0x12, 0x34, 0x56],
        sub: HALF,
    }];
    // an accent 2 px wide, two rows over the letter; a sign of its own
    static M: More = More {
        codes: &[0xA9, 0xF6],
        extras: &[
            Extra {
                at: 0,
                w: 1,
                h: 1,
                left: 0,
                top: 1,
                advance: 7,
                base: 0,
            },
            Extra {
                at: 1,
                w: 2,
                h: 1,
                left: 0,
                top: 4,
                advance: 5,
                base: b'o',
            },
        ],
        cover: &[0xF0, 0xAB],
    };
    static F: Font = Font {
        line: 6,
        ascent: 5,
        first: b'o',
        glyphs: &O,
        glow: None,
        glows: false,
        more: Some(&M),
    };
    let t = "oö©ż".as_bytes();
    assert_eq!(F.width(t), 5 + 5 + 7, "a letter it lacks takes nothing");
    let l: std::vec::Vec<Letter> = F.letters(t).map(|(_, l)| l).collect();
    assert_eq!(l.len(), 3);
    let o = l[1];
    assert_eq!((o.w, o.h, o.left, o.top, o.advance), (4, 4, 0, 4, 5));
    let mut rows = [[0u8; 4]; 4];
    for (y, r) in rows.iter_mut().enumerate() {
        assert!(o.row_into(y, r));
    }
    let v = |s: [u8; 4]| s.map(|c| c * 17);
    assert_eq!(
        rows,
        [
            v([10, 11, 0, 0]),
            v([0; 4]),
            v([0, 1, 2, 3]),
            v([0, 4, 5, 6])
        ]
    );
    assert!(!o.row_into(4, &mut rows[0]) && !o.row_into(0, &mut [0; 3]));
    assert_eq!(F.width(&t[..2]), 5, "a letter cut in half takes nothing");
    let plain = Font { more: None, ..F };
    assert_eq!(plain.width("oö".as_bytes()), 5);
}
