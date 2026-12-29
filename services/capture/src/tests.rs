use alloc::boxed::Box;
use alloc::vec::Vec;

use rp_draw::pics::{Pic, Pics};
use rp_draw::{Cmd, Font, Frame, Glyph, Image, LayerOp, PanelArt, Rect};

use super::player::{Item, Player};
use super::*;

impl Sink for Vec<u8> {
    fn put(&mut self, b: &[u8]) {
        self.extend_from_slice(b);
    }
}

fn font() -> &'static Font {
    let glyphs: Vec<Glyph> = (0..95u8)
        .map(|i| Glyph {
            w: 3,
            h: 4,
            left: -1,
            top: 4,
            advance: 4,
            cover: Box::leak(Box::new([i; 12])),
            sub: 0,
        })
        .collect();
    Box::leak(Box::new(Font {
        line: 12,
        ascent: 9,
        first: 32,
        glyphs: Box::leak(glyphs.into_boxed_slice()),
        glow: None,
        glows: false,
        more: None,
    }))
}

fn image(seed: u32) -> &'static Image {
    let px: Vec<u32> = (0..16).map(|i| (i * 0x0101_0101) ^ seed).collect();
    Box::leak(Box::new(Image {
        w: 4,
        h: 4,
        px: Box::leak(px.into_boxed_slice()),
    }))
}

fn art() -> &'static PanelArt {
    let mut rows = [0u32; 64];
    for (i, r) in rows.iter_mut().enumerate() {
        *r = 0x8000_0000 | i as u32;
    }
    Box::leak(Box::new(PanelArt {
        radius: 6,
        rows: Box::leak(Box::new(rows)),
        top: [1, 2],
        bottom: [3, 4],
        side: 5,
        corners: [image(1), image(2), image(3), image(4)],
        frost: true,
        xf: rp_draw::Xf::NONE,
    }))
}

/// A frame with every command.
fn every(
    f: &mut Frame,
    font: &'static Font,
    art: &'static PanelArt,
    img: &'static Image,
    pic: Pic,
    n: u16,
) {
    f.clear();
    f.set_floor(Some((Rect::new(0, 36, 480, 560), 0xFF10_2030, 0xFF30_2010)));
    f.set_floor_picture(true);
    // A strength other than the approved 50 beside the floor (both in
    // the body: os-0011's replay read them in the wrong order), varied
    // with the frame.
    f.set_streak_look(rp_draw::frost::Streaks::LIGHT.at_strength(20 + (n % 7) as u8));
    f.damage(Rect::new(0, 0, 480, 36));
    f.damage(Rect::new(10, 300, 100, 20));
    f.push(Cmd::Fill {
        r: Rect::new(0, 0, 480, 640),
        color: 0x8020_4060,
    });
    f.push(Cmd::HGradient {
        r: Rect::new(1, 2, 3, 4),
        left: 1,
        right: 2,
    });
    f.push(Cmd::Tint {
        r: Rect::new(5, 6, 7, 8),
        color: 3,
    });
    f.push(Cmd::Outline {
        r: Rect::new(9, 10, 11, 12),
        color: 4,
    });
    f.push(Cmd::Image { x: 13, y: 14, img });
    f.push(Cmd::Pic { x: 15, y: -16, pic });
    f.push(Cmd::Cover {
        x: 17,
        y: 18,
        pic,
        color: 5,
    });
    f.push(Cmd::Pic16 { x: 19, y: 20, pic });
    for op in [
        LayerOp::Capture { part: 1, of: 4 },
        LayerOp::Show {
            card: Rect::new(1, 1, 2, 2),
            from: Rect::new(3, 3, 4, 4),
            arriving_in_card: true,
            band: 36,
        },
        LayerOp::Land,
        LayerOp::Depth { p: 200, back: true },
    ] {
        f.push(Cmd::Layers { op });
    }
    f.text(20, 40 + n, font, 0xFFFF_FFFF, b"12:00 PM");
    f.push(Cmd::Clip {
        r: Rect::new(0, 36, 480, 500),
    });
    f.push(Cmd::Moving {
        r: Rect::new(0, 36, 480, 500),
        offset: -(i32::from(n)),
    });
    f.push(Cmd::Panel {
        r: Rect::new(16, 80, 448, 120),
        art,
        cut: n,
        left: n % 3,
    });
}

/// Re-encodes `f` to compare: the body bytes are the frame.
#[allow(dead_code)]
fn body_of(f: &Frame, r: &Recorder) -> Vec<u8> {
    let ids = Ids {
        fonts: &r.fonts,
        images: &r.images,
        arts: &r.arts,
    };
    let mut space = alloc::vec![0u8; BODY];
    let mut w = wire::Writer::new(&mut space);
    body::put(f, &(0..0), &ids, &mut w);
    w.written().to_vec()
}

#[test]
fn every_command_comes_back_as_it_was_drawn() {
    let (font, art, img) = (font(), art(), image(9));
    let mut block = alloc::vec![0u32; Pics::words(&[(8, 8, 2)])];
    let pics = Pics::new(&mut block, &[(8, 8, 2)]);
    let pic = pics.alloc(8, 8).unwrap();
    pics.write(pic, |w| {
        for (i, x) in w.iter_mut().enumerate() {
            *x = i as u32 * 7;
        }
    });
    let words = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"test-build", 1000, &mut file).unwrap();
    let mut frames = Vec::new();
    for n in 0..5u16 {
        let mut f = Frame::new();
        every(&mut f, font, art, img, pic, n / 2);
        rec.frame(1000 + 33 * u64::from(n), &f, 0..0, &words, &mut file);
        frames.push(body_of(&f, &rec));
    }
    assert_eq!(rec.stopped(), None);
    // Frames 1 and 3 drew as 0 and 2 did: not recorded.
    assert_eq!((rec.frames, rec.same), (3, 2));
    let rec_ids = (rec.fonts.n, rec.images.n, rec.arts.n);
    rec.end(1200, &mut file);
    assert_eq!(rec_ids, (1, 5, 1));

    // Played back: the pictures handed out, then frames 0, 2 and 4.
    let mut p = Player::new(&file).unwrap();
    let mut got = Vec::new();
    let mut header = None;
    let mut end = None;
    let mut store_block = alloc::vec![0u32; Pics::words(&[(8, 8, 2)])];
    let store = Pics::new(&mut store_block, &[(8, 8, 2)]);
    let mut map = alloc::collections::BTreeMap::new();
    while let Some(item) = p.read().unwrap() {
        match item {
            Item::Header { build, w, h } => header = Some((build.to_vec(), w, h)),
            Item::Pic { key } => {
                let d = p.pic(key).unwrap();
                let words = d.words.clone();
                let h = store.alloc(d.w, d.h).unwrap();
                store.write(h, |w| w.copy_from_slice(&words));
                map.insert(key, h);
            }
            Item::Frame { t } => {
                let mut f = Frame::new();
                p.frame(&mut f, &|k| map.get(&k).copied()).unwrap();
                got.push((t, f));
            }
            Item::End { t } => end = Some(t),
            Item::Event { .. } => unreachable!(),
        }
    }
    assert_eq!(header, Some((b"test-build".to_vec(), 480, 640)));
    assert_eq!(end, Some(200));
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), [0, 66, 132]);
    // The pictures came back word for word.
    let back = map.values().next().copied().unwrap();
    assert_eq!(
        store.read(back, <[u32]>::to_vec),
        pics.read(pic, <[u32]>::to_vec)
    );
    // Each frame as it was drawn: every command, its text, its floor and
    // dirty rectangles (the statics are new copies: compared by content,
    // which their Debug prints whole).
    for (k, (_, f)) in got.iter().enumerate() {
        let mut want = Frame::new();
        every(&mut want, font, art, img, pic, k as u16);
        let show = |f: &Frame| {
            let mut v: Vec<alloc::string::String> = f
                .cmds()
                .map(|c| match c {
                    Cmd::Text { text, .. } => alloc::format!("{c:?} {:?}", f.text_of(*text)),
                    _ => alloc::format!("{c:?}"),
                })
                .collect();
            v.push(alloc::format!(
                "{:?} {} {:?} {:?}",
                f.floor(),
                f.floor_picture(),
                f.streak_look(),
                f.dirty()
            ));
            v
        };
        assert_eq!(show(f), show(&want), "frame {k}");
    }
    let _ = frames;
}

#[test]
fn a_hidden_mark_is_left_out_and_a_band_never_skips_a_screen() {
    // R554: the recorder's own mark (its commands' range) is not recorded;
    // a frame drawn elsewhere (a page's band) is recorded even when it is
    // the last again, and the screen frame after it is never skipped
    // against it.
    let pics_block = &mut alloc::vec![0u32; Pics::words(&[(8, 8, 1)])];
    let pics = Pics::new(pics_block, &[(8, 8, 1)]);
    let words = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let fill = |f: &mut Frame, c: u32| {
        f.push(Cmd::Fill {
            r: Rect::new(0, 0, 10, 10),
            color: c,
        });
    };
    let mut screen = Frame::new();
    fill(&mut screen, 1);
    fill(&mut screen, 0xFFE0_3C3C);
    fill(&mut screen, 3);
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
    rec.frame(0, &screen, 1..2, &words, &mut file);
    rec.frame(10, &screen, 1..2, &words, &mut file);
    assert_eq!((rec.frames, rec.same), (1, 1));
    rec.frame_to(20, &screen, &words, &mut file);
    rec.frame_to(30, &screen, &words, &mut file);
    rec.frame(40, &screen, 1..2, &words, &mut file);
    assert_eq!(
        (rec.frames, rec.same),
        (4, 1),
        "bands kept, the screen after them too"
    );
    rec.end(50, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut counts = Vec::new();
    while let Some(i) = p.read().unwrap() {
        if let Item::Frame { .. } = i {
            let mut f = Frame::new();
            p.frame(&mut f, &|_| None).unwrap();
            counts.push(f.cmds().count());
        }
    }
    assert_eq!(
        counts,
        [2, 3, 3, 2],
        "the mark left out of the screen frames only"
    );
}

/// R561: a picture bigger than a frame's share is defined over several
/// frames, resumed where it stopped; the screen's frames wait until it is
/// whole and are recorded from then on; the player gets it word for word.
#[test]
fn a_big_picture_is_defined_a_share_a_frame_and_comes_back_whole() {
    let (w, h) = (128u16, 96u16); // 12,288 words: three frames' shares
    let mut block = alloc::vec![0u32; Pics::words(&[(w, h, 1)])];
    let pics = Pics::new(&mut block, &[(w, h, 1)]);
    let pic = pics.alloc(w, h).unwrap();
    pics.write(pic, |px| {
        for (i, x) in px.iter_mut().enumerate() {
            *x = (i as u32).wrapping_mul(2_654_435_761);
        }
    });
    let words = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"b", 0, &mut file).unwrap();
    let need =
        (usize::from(w) * usize::from(h)).div_ceil(crate::PIC_WORDS_ARMING.max(PIC_PART / 4));
    for n in 0..need as u64 + 2 {
        let mut f = Frame::new();
        f.push(Cmd::Pic { x: 0, y: 0, pic });
        f.push(Cmd::Fill {
            r: rp_draw::Rect::new(0, 0, 4, 4),
            color: 0xFF00_0000 | n as u32,
        });
        rec.frame(33 * n, &f, 0..0, &words, &mut file);
    }
    // Before the first frame recorded they arm (not counted as waits).
    assert_eq!(
        rec.arming as usize,
        need - 1,
        "frames that only defined before the first recorded"
    );
    assert_eq!(rec.waited, 0);
    assert_eq!(rec.frames, 3, "recorded once the picture was whole");
    rec.end(1000, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut whole = None;
    let mut frames = 0;
    while let Some(item) = p.read().unwrap() {
        match item {
            Item::Pic { key } => whole = Some(p.pic(key).unwrap().words.clone()),
            Item::Frame { .. } => {
                assert!(whole.is_some(), "a frame before its picture");
                frames += 1;
            }
            _ => {}
        }
    }
    assert_eq!(frames, 3);
    assert_eq!(Some(whole.unwrap()), pics.read(pic, <[u32]>::to_vec));
}

/// A frame using the renderer's layers is never one that waits for its
/// pictures (its op is state: a capture's part dropped left the replay's
/// layer B holding the last app's window, 2026-12-06): every part is
/// recorded, and never holds the screen for its pictures (today-0271, the
/// fps slowdowns: 2.9 s in one frame): a share a frame, the rest while the
/// screen is still, word for word.
#[test]
fn a_layers_frame_is_never_dropped_and_never_sends_all_its_pictures() {
    let (w, h) = (480u16, 640u16); // a page of Today's
    let mut block = alloc::vec![0u32; Pics::words(&[(w, h, 1)])];
    let pics = Pics::new(&mut block, &[(w, h, 1)]);
    let pic = pics.alloc(w, h).unwrap();
    // (as a photo: nothing to squeeze)
    pics.write(pic, |px| {
        let mut x = 0x2545_F491_u32;
        for p in px.iter_mut() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *p = x;
        }
    });
    let want = pics.read(pic, <[u32]>::to_vec).unwrap();
    let words = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"b", 0, &mut file).unwrap();
    // recording already, as it was
    rec.frame(0, &Frame::new(), 0..0, &words, &mut file);
    for part in 0..4u8 {
        let before = rec.def_bytes;
        let mut f = Frame::new();
        f.push(Cmd::Pic { x: 0, y: 0, pic });
        f.push(Cmd::Layers {
            op: rp_draw::LayerOp::Capture { part, of: 4 },
        });
        rec.frame(33 * u64::from(part), &f, 0..0, &words, &mut file);
        let sent = rec.def_bytes - before;
        assert!(sent <= 5 * PIC_PART as u64, "{sent} bytes in one frame");
    }
    assert_eq!(rec.waited, 0, "no layers frame waited");
    assert_eq!(rec.frames, 5, "every capture part recorded");
    let mut passes = 0;
    loop {
        let before = rec.def_bytes;
        let more = rec.catch_up(&words, &mut file);
        assert!(rec.def_bytes - before <= 3 * PIC_PART as u64);
        passes += 1;
        if !more {
            break;
        }
        assert!(passes < 2_000, "it ends");
    }
    rec.end(1000, &mut file);
    let mut p = Player::new(&file).unwrap();
    let (mut defined, mut frames) = (false, 0);
    while let Some(item) = p.read().unwrap() {
        match item {
            Item::Pic { key } => {
                defined = true;
                assert_eq!(p.pic(key).unwrap().words, want);
            }
            Item::Frame { .. } => frames += 1,
            _ => {}
        }
    }
    assert!(defined, "whole in the end, for the replay to read ahead");
    assert_eq!(frames, 5);
}

/// today-0274: the first second of a recording ran at 5 to 14 fps, each of
/// its frames defining a whole share. Now a frame defines little and the
/// passes between send the rest: fewer frames before the first recorded
/// than by the frames alone, and never a frame before its picture there.
#[test]
fn a_recording_s_first_pictures_are_sent_between_the_frames() {
    let (w, h) = (96u16, 96u16);
    let run = |between: usize| {
        let mut block = alloc::vec![0u32; Pics::words(&[(w, h, 1)])];
        let pics = Pics::new(&mut block, &[(w, h, 1)]);
        let pic = pics.alloc(w, h).unwrap();
        pics.write(pic, |px| {
            for (i, x) in px.iter_mut().enumerate() {
                *x = (i as u32).wrapping_mul(2_654_435_761);
            }
        });
        let words = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
        let mut file = Vec::new();
        let mut space = crate::Space::new();
        let mut rec = Recorder::new(space.room(), b"b", 0, &mut file).unwrap();
        assert!(!rec.arm_on(&words, &mut file), "no frame seen yet");
        let mut n = 0u64;
        while rec.frames < 2 {
            let mut f = Frame::new();
            f.push(Cmd::Pic { x: 0, y: 0, pic });
            f.push(Cmd::Fill {
                r: rp_draw::Rect::new(0, 0, 4, 4),
                color: 0xFF00_0000 | n as u32,
            });
            let before = rec.def_bytes;
            rec.frame(33 * n, &f, 0..0, &words, &mut file);
            let sent = rec.def_bytes - before;
            assert!(sent <= PIC_PART as u64 + 64, "{sent} bytes in a frame");
            for _ in 0..between {
                rec.arm_on(&words, &mut file);
            }
            n += 1;
            assert!(n < 200, "it begins");
        }
        rec.end(33 * n, &mut file);
        let mut p = Player::new(&file).unwrap();
        let mut whole = false;
        while let Some(item) = p.read().unwrap() {
            match item {
                Item::Pic { key } => {
                    let want = pics.read(pic, <[u32]>::to_vec);
                    assert_eq!(Some(p.pic(key).unwrap().words.clone()), want);
                    whole = true;
                }
                Item::Frame { .. } => assert!(whole, "a frame before its picture"),
                _ => {}
            }
        }
        rec.arming
    };
    let (alone, helped) = (run(0), run(2));
    assert!(helped * 2 < alone, "{helped} frames against {alone}");
}

/// R576: a held face's part comes back byte for byte after its head; a
/// part longer than [`PIC_PART`] is cut there, and a damaged squeeze is
/// refused, never made up.
#[test]
fn a_squeezed_event_comes_back_byte_for_byte_after_its_head() {
    // Half a screen's row pattern (squeezes well) then noise (barely).
    let mut raw: Vec<u8> = (0..PIC_PART / 2).map(|i| (i % 96) as u8).collect();
    let mut x = 0x2545_F491_u32;
    raw.extend((0..PIC_PART / 2 + 300).map(|_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    }));
    let head = [7u8, 1, 2, 3, 4, 5, 6, 7];
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
    rec.event_squeezed(15, event::FACE_PART, &head, &raw, &mut file);
    rec.event_squeezed(16, event::FACE_PART, &head, &[], &mut file);
    rec.end(20, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut got = Vec::new();
    while let Some(i) = p.read().unwrap() {
        if let Item::Event { t, kind, data } = i {
            assert_eq!(kind, event::FACE_PART);
            assert_eq!(data[..head.len()], head, "the head as it was");
            got.push((t, data[head.len()..].to_vec()));
        }
    }
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].0, 15);
    assert_eq!(
        player::unsqueeze(&got[0].1, PIC_PART).as_deref(),
        Some(&raw[..PIC_PART]),
        "cut at a part, every byte back"
    );
    assert!(got[0].1.len() < PIC_PART, "squeezed");
    assert_eq!(player::unsqueeze(&got[1].1, 0).as_deref(), Some(&[][..]));
    // Damaged: cut short, or asked for more than it holds.
    let short = &got[0].1[..got[0].1.len() / 2];
    assert_eq!(player::unsqueeze(short, PIC_PART), None);
    assert_eq!(player::unsqueeze(&got[0].1, PIC_PART + 1), None);
}

/// R557: back from a game (`lent_back`), a picture whose words are the
/// same is not defined again (the player still holds it); one whose words
/// changed under the same key is, and the player gets the new words.
#[test]
fn after_a_game_only_a_changed_picture_is_defined_again() {
    let (w, h) = (16u16, 8u16);
    let mut block = alloc::vec![0u32; Pics::words(&[(w, h, 2)])];
    let pics = Pics::new(&mut block, &[(w, h, 2)]);
    let (a, b) = (pics.alloc(w, h).unwrap(), pics.alloc(w, h).unwrap());
    for (p, seed) in [(a, 1u32), (b, 2)] {
        pics.write(p, |px| {
            for (i, x) in px.iter_mut().enumerate() {
                *x = (i as u32 ^ seed).wrapping_mul(2_654_435_761);
            }
        });
    }
    // The game overwrites b's memory under the same key (a sealed
    // picture can't be written: the store's own rule), as the 2700G's
    // memory can be while a game has it.
    let overwritten = core::cell::Cell::new(false);
    let words = |p: Pic, f: &mut dyn FnMut(&[u32])| {
        if p == b && overwritten.get() {
            f(&[0x00AB_CDEF; 16 * 8]);
            return true;
        }
        pics.read(p, |w| f(w)).is_some()
    };
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"b", 0, &mut file).unwrap();
    let frame = |n: u32| {
        let mut f = Frame::new();
        f.push(Cmd::Pic { x: 0, y: 0, pic: a });
        f.push(Cmd::Pic {
            x: 20,
            y: 0,
            pic: b,
        });
        f.push(Cmd::Fill {
            r: rp_draw::Rect::new(0, 0, 4, 4),
            color: 0xFF00_0000 | n,
        });
        f
    };
    rec.frame(0, &frame(0), 0..0, &words, &mut file);
    let before = rec.def_bytes;
    // the game had the 2700G; b's words changed meanwhile
    rec.lent_back();
    overwritten.set(true);
    rec.frame(33, &frame(1), 0..0, &words, &mut file);
    rec.frame(66, &frame(2), 0..0, &words, &mut file);
    assert!(
        rec.def_bytes > before,
        "b defined again ({before} -> {}, a {:#x} b {:#x}, {:?})",
        rec.def_bytes,
        a.key(),
        b.key(),
        rec.stopped()
    );
    rec.end(1000, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut defined = Vec::new();
    while let Some(item) = p.read().unwrap() {
        if let Item::Pic { key } = item {
            defined.push((key, p.pic(key).unwrap().words.clone()));
        }
    }
    let keys: Vec<u32> = defined.iter().map(|d| d.0).collect();
    assert_eq!(keys, [a.key(), b.key(), b.key()], "a once, b twice");
    assert!(defined[2].1.iter().all(|&x| x == 0x00AB_CDEF));
}

/// os-0016: a recording begun on a screen with many fonts, images and
/// arts defined them all in its first frame (the screen frozen 4.6 s); now
/// the first frames define a share each, fonts and arts charged to it, and
/// the recording begins with the first frame wholly defined.
#[test]
fn a_recording_begins_by_defining_a_share_a_frame_never_all_at_once() {
    static PX: [u32; 4096] = [0xFF12_3456; 4096];
    static IMGS: [Image; 6] = [
        Image {
            w: 64,
            h: 64,
            px: &PX,
        },
        Image {
            w: 64,
            h: 64,
            px: &PX,
        },
        Image {
            w: 64,
            h: 64,
            px: &PX,
        },
        Image {
            w: 64,
            h: 64,
            px: &PX,
        },
        Image {
            w: 64,
            h: 64,
            px: &PX,
        },
        Image {
            w: 64,
            h: 64,
            px: &PX,
        },
    ];
    let none = |_: Pic, _: &mut dyn FnMut(&[u32])| false;
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"b", 0, &mut file).unwrap();
    let mut defined = Vec::new();
    for n in 0..8u64 {
        let mut f = Frame::new();
        for img in &IMGS {
            f.push(Cmd::Image { x: 0, y: 0, img });
        }
        let before = rec.def_bytes;
        rec.frame(33 * n, &f, 0..0, &none, &mut file);
        defined.push(rec.def_bytes - before);
    }
    assert!(rec.arming >= 2, "armed over frames: {}", rec.arming);
    assert!(rec.frames >= 1, "recorded once whole");
    let most = (crate::PIC_WORDS_A_FRAME * 4) as u64 + 4096 * 4 + 64;
    assert!(
        defined.iter().all(|&b| b <= most),
        "a share a frame (one image may cross it): {defined:?}"
    );
}

/// R890: the recording of 2026-12-17 stopped taking frames after a game
/// (the apps, reopened, drew with fonts at new addresses), and LegacySync
/// held the game's last frame for the rest of the video. Three tables'
/// worth of fonts, a new one a frame: every frame recorded, and each comes
/// back with its own font.
#[test]
fn a_recording_never_stops_for_its_tables_filling() {
    let fonts: Vec<&'static Font> = (0..3 * FONTS).map(|_| font()).collect();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"r890", 0, &mut file).unwrap();
    let none = |_: Pic, _: &mut dyn FnMut(&[u32])| false;
    for (n, &font) in fonts.iter().enumerate() {
        let mut f = Frame::new();
        // the earlier fonts too, as a screen's other words would be
        if n > 0 {
            f.text(0, 0, fonts[n - 1], 0xFFFF_FFFF, b"before");
        }
        f.text(0, 20, font, 0xFFFF_FFFF, b"new");
        rec.frame(33 * n as u64, &f, 0..0, &none, &mut file);
    }
    assert_eq!(rec.stopped(), None, "never stopped");
    assert_eq!(rec.frames as usize, fonts.len(), "every frame recorded");
    // each past the table's room took one place, and nothing was sent twice
    assert_eq!(rec.cleared as usize, 2 * FONTS, "places made");
    rec.end(10_000, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut got = 0;
    while let Some(item) = p.read().unwrap() {
        if let Item::Frame { .. } = item {
            let mut f = Frame::new();
            p.frame(&mut f, &|_| None).unwrap();
            let texts: Vec<&Font> = f
                .cmds()
                .filter_map(|c| match *c {
                    Cmd::Text { font, .. } => Some(font),
                    _ => None,
                })
                .collect();
            assert_eq!(texts.len(), if got == 0 { 1 } else { 2 }, "frame {got}");
            // the played font is the one defined for it: same glyph shapes
            let want = fonts[got];
            let last = texts.last().unwrap();
            assert_eq!(last.glyphs.len(), want.glyphs.len());
            assert_eq!(last.glyphs[1].cover, want.glyphs[1].cover);
            got += 1;
        }
    }
    assert_eq!(got, fonts.len(), "every frame played back");
}

/// R1075: going between Today and apps sends each font once, never all of
/// them again (today-0271 and 0272: 412 KB of fonts in one frame, seen in
/// the recordings, held the screen 2.3 to 2.9 s): four screens of six
/// fonts each, round and round, drawn elsewhere too (the kept screen,
/// which has no share).
#[test]
fn going_between_apps_never_sends_a_font_again() {
    let fonts: Vec<&'static Font> = (0..24).map(|_| font()).collect();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"r1075", 0, &mut file).unwrap();
    let none = |_: Pic, _: &mut dyn FnMut(&[u32])| false;
    // recording already, as it was
    rec.frame(0, &Frame::new(), 0..0, &none, &mut file);
    let mut first = 0;
    for n in 0..40usize {
        let mut f = Frame::new();
        for font in &fonts[n % 4 * 6..n % 4 * 6 + 6] {
            f.text(0, 0, font, 0xFFFF_FFFF, b"words");
        }
        rec.frame_to(33 * n as u64, &f, &none, &mut file);
        if n == 7 {
            first = rec.def_bytes;
        }
    }
    assert!(first > 0);
    assert_eq!(rec.def_bytes, first, "nothing sent again");
    assert_eq!((rec.cleared, rec.stopped()), (0, None));
}

/// R898, R899: a picture renewed with its rows said goes into the
/// recording as those rows (Notes' ink: a stroke's rows, not the layer),
/// and the player makes each version back word for word.
#[test]
fn a_renewed_picture_goes_as_its_changed_rows_and_comes_back_whole() {
    let block: &'static mut [u32] =
        alloc::boxed::Box::leak(alloc::vec![0u32; Pics::words(&[(8, 8, 2)])].into_boxed_slice());
    let pics: &'static Pics<'static> =
        alloc::boxed::Box::leak(alloc::boxed::Box::new(Pics::new(block, &[(8, 8, 2)])));
    let mut pic = pics.alloc(8, 8).unwrap();
    pics.write(pic, |w| {
        for (i, x) in w.iter_mut().enumerate() {
            *x = i as u32;
        }
    });
    let words = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"test-build", 1000, &mut file).unwrap();
    rec.store = Some(pics);
    let mut want = Vec::new();
    for n in 0..4u32 {
        if n > 0 {
            pic = pics.renew(pic).unwrap();
            let row = (n * 2) as usize;
            pics.write(pic, |w| {
                for x in &mut w[row * 8..row * 8 + 8] {
                    *x = 1000 + n;
                }
            });
            pics.rows(pic, row as u16, row as u16);
        }
        let mut f = Frame::new();
        f.push(Cmd::Pic { x: 0, y: 0, pic });
        rec.frame(1000 + 33 * u64::from(n), &f, 0..0, &words, &mut file);
        want.push(pics.read(pic, <[u32]>::to_vec).unwrap());
    }
    assert_eq!(rec.stopped(), None);
    assert_eq!(rec.rows_sent, 3, "each renewal as its one row");
    rec.end(1200, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut got = Vec::new();
    while let Some(item) = p.read().unwrap() {
        if let Item::Pic { key } = item {
            got.push(p.pic(key).unwrap().words.clone());
        }
    }
    assert_eq!(got, want);
}

/// R898: a frame naming a picture the recording never had is drawn
/// without it, everything else as it was (it was left out whole: the
/// Notes, the map page, the album row, 2026-12-19).
#[test]
fn a_frame_is_drawn_without_a_picture_it_never_had() {
    let mut block = alloc::vec![0u32; Pics::words(&[(8, 8, 2)])];
    let pics = Pics::new(&mut block, &[(8, 8, 2)]);
    let pic = pics.alloc(8, 8).unwrap();
    let none = |_: Pic, _: &mut dyn FnMut(&[u32])| false;
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"test-build", 1000, &mut file).unwrap();
    let mut f = Frame::new();
    f.push(Cmd::Fill {
        r: rp_draw::Rect::new(1, 2, 3, 4),
        color: 0xFF12_3456,
    });
    f.push(Cmd::Pic { x: 0, y: 0, pic });
    f.push(Cmd::Fill {
        r: rp_draw::Rect::new(5, 6, 7, 8),
        color: 0xFF65_4321,
    });
    rec.frame(1000, &f, 0..0, &none, &mut file);
    rec.end(1100, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut drawn = None;
    while let Some(item) = p.read().unwrap() {
        if let Item::Frame { .. } = item {
            let mut g = Frame::new();
            assert!(p.frame(&mut g, &|_| None).is_err());
            p.frame_without(&mut g, &|_| None).unwrap();
            drawn = Some(g.cmds().filter(|c| matches!(c, Cmd::Fill { .. })).count());
            assert!(!g.cmds().any(|c| matches!(c, Cmd::Pic { .. })));
        }
    }
    assert_eq!(drawn, Some(2));
}

/// R898: a picture its maker gave a recipe for (Music's turning sleeve)
/// goes into the recording as the recipe, its cover before it, and the
/// player makes the very words the app painted; one the player can't make
/// (a map without its card) is left out, never a wrong picture.
#[test]
fn a_sleeve_goes_as_its_recipe_and_comes_back_word_for_word() {
    use rp_draw::sleeve;
    const N: u16 = 64;
    let w = 120u16;
    let classes = [(N / 2, N, 1), (w / 2, sleeve::TALL, 1), (8, 8, 1)];
    let block: &'static mut [u32] =
        alloc::boxed::Box::leak(alloc::vec![0u32; Pics::words(&classes)].into_boxed_slice());
    let pics: &'static Pics<'static> =
        alloc::boxed::Box::leak(alloc::boxed::Box::new(Pics::new(block, &classes)));
    let cover = pics.alloc(N / 2, N).unwrap();
    pics.write(cover, |px| {
        for (i, x) in px.iter_mut().enumerate() {
            *x = (i as u32).wrapping_mul(0x9E37_79B9);
        }
    });
    let a = sleeve::recipe(w, 40, true, true, N);
    let pic = pics.alloc(w / 2, sleeve::TALL).unwrap();
    let words = pics.read(cover, <[u32]>::to_vec).unwrap();
    pics.write(pic, |out| {
        sleeve::from_recipe(a, cover.key(), Some(&words), out).unwrap();
    });
    pics.recipe(pic, a, cover.key(), 0);
    let painted = pics.read(pic, <[u32]>::to_vec).unwrap();
    // a map's: the player has no maker for it here
    let map = pics.alloc(8, 8).unwrap();
    pics.recipe(map, 2, 1, 2);
    let read = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"test-build", 1000, &mut file).unwrap();
    rec.store = Some(pics);
    // recording already
    rec.frame(1000, &Frame::new(), 0..0, &read, &mut file);
    let mut f = Frame::new();
    f.push(Cmd::Pic16 { x: 0, y: 0, pic });
    f.push(Cmd::Pic {
        x: 0,
        y: 0,
        pic: map,
    });
    rec.frame(1000, &f, 0..0, &read, &mut file);
    assert_eq!(rec.recipes_sent, 2);
    rec.end(1100, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut got = alloc::collections::BTreeMap::new();
    while let Some(item) = p.read().unwrap() {
        if let Item::Pic { key } = item {
            got.insert(key, p.pic(key).unwrap().words.clone());
        }
    }
    assert_eq!(got.get(&pic.key()), Some(&painted));
    assert_eq!(got.get(&cover.key()), Some(&words));
    assert_eq!(got.get(&map.key()), None);
}

/// R926 (2026-12-20: the capture got Music's hero wrong): the record's
/// turning label goes as its recipe (turn, cover), its cover first,
/// every frame a few bytes, and comes back word for word; a label of one
/// color too.
#[test]
fn a_turning_label_goes_as_its_recipe_and_comes_back_word_for_word() {
    use rp_draw::turn;
    const N: u16 = 96;
    let side = turn::SIDE as u16;
    let classes = [(N / 2, N, 1), (side, side, 3)];
    let block: &'static mut [u32] =
        alloc::boxed::Box::leak(alloc::vec![0u32; Pics::words(&classes)].into_boxed_slice());
    let pics: &'static Pics<'static> =
        alloc::boxed::Box::leak(alloc::boxed::Box::new(Pics::new(block, &classes)));
    let cover = pics.alloc(N / 2, N).unwrap();
    pics.write(cover, |px| {
        for (i, x) in px.iter_mut().enumerate() {
            *x = (i as u32).wrapping_mul(0x9E37_79B9);
        }
    });
    let words = pics.read(cover, <[u32]>::to_vec).unwrap();
    let a = turn::recipe(77, N);
    let pic = pics.alloc_exact(side, side).unwrap();
    pics.write(pic, |out| {
        turn::label(
            77,
            usize::from(N),
            |cx, cy| {
                let w = words[cy * usize::from(N / 2) + cx / 2];
                turn::rgb_of_565((w >> (16 * (cx & 1))) as u16)
            },
            out,
        );
    });
    pics.recipe(pic, a, cover.key(), 0);
    let painted = pics.read(pic, <[u32]>::to_vec).unwrap();
    let plain = pics.alloc_exact(side, side).unwrap();
    pics.write(plain, |out| turn::label(5, 1, |_, _| 0xFF12_3456, out));
    pics.recipe(plain, turn::recipe(5, 0), 0xFF12_3456, 0);
    // (R1059: and one with a coverless station's bands)
    let banded = pics.alloc_exact(side, side).unwrap();
    let two = (0xFFF5_851A, 0xFFCC_2452);
    pics.write(banded, |out| {
        turn::from_recipe(turn::recipe(9, 0), two, None, out).unwrap();
    });
    // (as Music's own call carries it: no word for the second, R1101)
    pics.recipe(banded, turn::recipe(9, 0), two.0, 0);
    for (k, p) in turn::PAIRS.iter().enumerate() {
        assert_eq!(turn::partner(p.0), p.1, "pair {k} named by its first");
    }
    let banded_painted = pics.read(banded, <[u32]>::to_vec).unwrap();
    let plain_painted = pics.read(plain, <[u32]>::to_vec).unwrap();
    let read = |p: Pic, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"test-build", 1000, &mut file).unwrap();
    rec.store = Some(pics);
    // recording already
    rec.frame(1000, &Frame::new(), 0..0, &read, &mut file);
    let mut f = Frame::new();
    f.push(Cmd::Pic { x: 0, y: 0, pic });
    f.push(Cmd::Pic {
        x: 0,
        y: 0,
        pic: plain,
    });
    f.push(Cmd::Pic {
        x: 0,
        y: 0,
        pic: banded,
    });
    // (the cover, past one frame's share, goes first over two frames)
    for t in 0..4 {
        rec.frame(1000 + t * 17, &f, 0..0, &read, &mut file);
    }
    assert_eq!(rec.recipes_sent, 3);
    rec.end(1100, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut got = alloc::collections::BTreeMap::new();
    while let Some(item) = p.read().unwrap() {
        if let Item::Pic { key } = item {
            got.insert(key, p.pic(key).unwrap().words.clone());
        }
    }
    assert_eq!(got.get(&pic.key()), Some(&painted));
    assert_eq!(got.get(&plain.key()), Some(&plain_painted));
    assert_eq!(got.get(&banded.key()), Some(&banded_painted));
    assert_eq!(got.get(&cover.key()), Some(&words));
}

/// R898: the radar's rain frame goes as its number then its relay file
/// (~11 KB, larger than a squeezed part), every byte back, and a frame
/// shown again goes as its number alone.
#[test]
fn a_rain_frame_comes_back_as_its_number_and_its_file() {
    let file_bytes: Vec<u8> = (0..11_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
    rec.event_with(10, event::RAIN, &[3], &file_bytes, &mut file);
    rec.event_with(20, event::RAIN, &[3], &[], &mut file);
    rec.end(30, &mut file);
    let mut p = Player::new(&file).unwrap();
    let mut got = Vec::new();
    while let Some(i) = p.read().unwrap() {
        if let Item::Event { t, kind, data } = i {
            assert_eq!(kind, event::RAIN);
            got.push((t, data.to_vec()));
        }
    }
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].1[0], 3);
    assert_eq!(got[0].1[1..], file_bytes[..]);
    assert_eq!(got[1], (20, vec![3]));
}

/// A font's letters past ASCII come back from a recording as they draw
/// (R1128), its plain ones unpacked; a font without them still ends where
/// it always did.
#[test]
fn a_font_keeps_its_letters_past_ascii() {
    static M: rp_draw::More = rp_draw::More {
        codes: &[0xE9],
        extras: &[rp_draw::Extra {
            at: 0,
            w: 2,
            h: 1,
            left: 1,
            top: 6,
            advance: 4,
            base: b' ',
        }],
        cover: &[0x5A],
    };
    static PLAIN: [Glyph; 1] = [Glyph {
        w: 3,
        h: 2,
        left: 0,
        top: 2,
        advance: 4,
        cover: &[0x12, 0x34, 0x56],
        sub: rp_draw::HALF,
    }];
    let base = Font {
        line: 12,
        ascent: 9,
        first: 32,
        glyphs: &PLAIN,
        glow: None,
        glows: false,
        more: None,
    };
    let with = Font {
        more: Some(&M),
        ..base
    };
    let (mut short, mut long) = (Vec::new(), Vec::new());
    body::put_font(&base, &mut To(&mut short));
    body::put_font(&with, &mut To(&mut long));
    assert!(long.starts_with(&short));
    // A glowing font comes back glowing, with those letters or without.
    for f in [&base, &with] {
        let mut o = Vec::new();
        body::put_font(&Font { glows: true, ..*f }, &mut To(&mut o));
        let back = player::font(&mut wire::Reader::new(&o)).expect("whole");
        assert!(back.glows && back.more.is_some() == f.more.is_some());
        assert_eq!(back.width("é".as_bytes()), f.width("é".as_bytes()));
    }
    for (f, bytes) in [(&base, &short), (&with, &long)] {
        let back = player::font(&mut wire::Reader::new(bytes)).expect("whole");
        let t = "é é".as_bytes();
        assert_eq!(back.width(t), f.width(t));
        let (a, b): (Vec<_>, Vec<_>) = (f.letters(t).collect(), back.letters(t).collect());
        assert_eq!(a.len(), b.len());
        for ((ka, a), (kb, b)) in a.iter().zip(&b) {
            assert_eq!((ka, a.w, a.h, a.left, a.top), (kb, b.w, b.h, b.left, b.top));
            let (mut x, mut y) = ([0u8; 8], [0u8; 8]);
            for r in 0..usize::from(a.h) {
                assert!(a.row_into(r, &mut x) && b.row_into(r, &mut y));
                assert_eq!(x, y, "row {r}");
            }
        }
    }
    let cut = &long[..long.len() - 1];
    assert!(
        player::font(&mut wire::Reader::new(cut)).is_none(),
        "cut short"
    );
}

/// R1244: the contrast dial the glass is drawn through comes back with the
/// frames drawn under it, though their lists are the same bytes; one that
/// never moves costs nothing.
#[test]
fn the_contrast_dial_comes_back_with_the_frames_drawn_through_it() {
    let words = |_: Pic, _: &mut dyn FnMut(&[u32])| false;
    let dials = [
        None,
        None,
        Some((5, false)),
        Some((5, false)),
        Some((5, true)),
        None,
    ];
    let mut screen = Frame::new();
    screen.push(Cmd::Fill {
        r: Rect::new(0, 0, 10, 10),
        color: 1,
    });
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
    for (i, d) in dials.into_iter().enumerate() {
        screen.set_dial(d);
        rec.frame(i as u64, &screen, 0..0, &words, &mut file);
    }
    rec.end(9, &mut file);
    assert_eq!((rec.frames, rec.same), (4, 2), "drawn again when it moved");
    let mut p = Player::new(&file).unwrap();
    let (mut got, mut events) = (Vec::new(), 0);
    while let Some(i) = p.read().unwrap() {
        match i {
            Item::Event { kind, .. } => events += usize::from(kind == event::DIAL),
            Item::Frame { t } => {
                let mut f = Frame::new();
                p.frame(&mut f, &|_| None).unwrap();
                got.push((t, f.dial()));
            }
            _ => {}
        }
    }
    let want = [
        (0, None),
        (2, Some((5, false))),
        (4, Some((5, true))),
        (5, None),
    ];
    assert_eq!(got, want);
    assert_eq!(events, 3);
}

/// R827: a recording read as it comes, cut anywhere, says the same things in
/// the same order as the whole file; and a stream watched as it is made has
/// its first frame before that frame's pictures.
#[test]
fn a_stream_read_as_it_comes_says_what_the_file_does() {
    let pics: &'static rp_draw::pics::Pics<'static> =
        Box::leak(Box::new(rp_draw::pics::Pics::new(
            Box::leak(vec![0u32; 256 * 256 * 2].into_boxed_slice()),
            &[(256, 256, 2)],
        )));
    let big = pics.alloc(256, 256).unwrap();
    pics.write(big, |w| {
        for (i, w) in w.iter_mut().enumerate() {
            *w = (i as u32).wrapping_mul(0x9E37_79B9);
        }
    });
    let read = |p, f: &mut dyn FnMut(&[u32])| pics.read(p, |w| f(w)).is_some();
    let mut file = Vec::new();
    let mut space = crate::Space::new();
    let mut rec = Recorder::new(space.room(), b"t", 0, &mut file).unwrap();
    rec.at_once();
    let mut f = Frame::new();
    f.push(Cmd::Pic {
        x: 0,
        y: 0,
        pic: big,
    });
    rec.frame(5, &f, 0..0, &read, &mut file);
    assert_eq!((rec.frames, rec.waited, rec.owes()), (1, 0, true));
    while rec.catch_up(&read, &mut file) {}
    assert!(!rec.owes());
    f.clear();
    f.push(Cmd::Fill {
        r: rp_draw::Rect::new(1, 2, 3, 4),
        color: 9,
    });
    rec.frame(20, &f, 0..0, &read, &mut file);
    rec.event(30, event::LOOK, &[1, 50], &mut file);
    rec.end(40, &mut file);

    let say = |i: &Item<'_>| std::format!("{i:?}");
    let mut whole = Vec::new();
    let mut p = Player::new(&file).unwrap();
    while let Some(i) = p.read().unwrap() {
        whole.push(say(&i));
    }
    for step in [1, 7, 512, 5000] {
        let (mut p, mut got, mut said) = (Player::live(), Vec::new(), Vec::new());
        let mut first = None;
        for part in file[8..].chunks(step) {
            got.extend_from_slice(part);
            let mut at = 0;
            while let Some((n, item)) = p.take(&got[at..]).unwrap() {
                if let Some(i) = item {
                    if let Item::Frame { .. } = i {
                        let body = p.body().to_vec();
                        let mut g = Frame::new();
                        p.again(&body, &mut g, &|_| None).unwrap();
                        first.get_or_insert((g.cmds().count(), said.len()));
                    }
                    said.push(say(&i));
                }
                at += n;
            }
            got.drain(..at);
        }
        assert_eq!(said, whole, "in pieces of {step}");
        // (the header, then the frame, its picture left out of it)
        assert_eq!(first, Some((0, 1)));
        assert!(got.is_empty());
    }
    // what is no record is said, never waited for
    assert!(
        Player::live()
            .take(&[1, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 1])
            .is_err()
    );
}
