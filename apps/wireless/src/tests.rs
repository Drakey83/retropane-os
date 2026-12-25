//! Wireless driven as the D-pad and the stylus drive it (the owner's rule
//! of 2026-12-03: every screen by both), in both layouts.

extern crate std;

use super::*;
use rp_app::{Fonts, Look, Now, PanelArt, Shapes, Text};
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::vec::Vec;

static FONT: Font = Font {
    line: 20,
    ascent: 16,
    first: 32,
    glyphs: &[],
    glow: None,
    glows: false,
    more: None,
};
static CORNER: Image = Image {
    w: 0,
    h: 0,
    px: &[],
};
static ROWS: [Argb; 64] = [0xFF20_2020; 64];
static ART: PanelArt = PanelArt {
    radius: 0,
    rows: &ROWS,
    top: [0, 0],
    bottom: [0, 0],
    side: 0,
    corners: [&CORNER, &CORNER, &CORNER, &CORNER],
    frost: false,
    xf: rp_draw::Xf::NONE,
};
static FONTS: Fonts = Fonts {
    ui: &FONT,
    label: &FONT,
    big: &FONT,
    num: &FONT,
    title: &FONT,
};
static LOOK: Look = Look {
    light: false,
    panel: &ART,
    pressed: &ART,
    key: &ART,
    key_down: &ART,
    on: &ART,
};

fn ctx() -> Ctx<'static, 'static> {
    Ctx {
        fonts: &FONTS,
        look: &LOOK,
        now: Now {
            day: 19_723,
            minute: 720,
        },
        pics: None,
        forecast: &[],
        us: true,
        clock12: true,
        utc_offset: 0,
        shapes: Box::leak(Box::new(Shapes::new())),
        clip: Box::leak(Box::new(core::cell::RefCell::new(Text::EMPTY))),
        pim: None,
        ms: 0,
        levels: None,
    }
}

fn draw(w: &mut Wireless) {
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *w, &mut f, &ctx());
}

/// Whether a draw says `words` as one text, the list scrolled to its foot
/// (the found devices' rows are its last).
fn shows(w: &mut Wireless, words: &[u8]) -> bool {
    // the offset is clamped by the draw that fits the list: one first
    w.start_at(30_000);
    draw(w);
    let mut f = Box::new(Frame::new());
    rp_app::guard::draw_through(&mut *w, &mut f, &ctx());
    f.cmds()
        .any(|c| matches!(*c, Cmd::Text { text, .. } if f.text_of(text) == words))
}

fn tap_hit(w: &mut Wireless, h: Hit) -> Reply {
    draw(w);
    let seen = w.hits.find(h);
    if seen.is_none_or(|r| w.list.under(r.y + r.h / 2)) {
        let r = w.nav.find(h).expect("on the page");
        w.list.scroll.set(i32::from(r.y) - 40);
        draw(w);
    }
    let r = w.hits.find(h).expect("drawn");
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    let cx = ctx();
    w.event(Event::PenDown { x, y }, &cx);
    w.event(Event::PenUp { x, y }, &cx)
}

/// Every target the D-pad reaches walking the page.
fn walk(w: &mut Wireless) -> Vec<Hit> {
    draw(w);
    let mut seen = Vec::new();
    for _ in 0..40 {
        for k in [Key::Down, Key::Right, Key::Left] {
            // layout B's left and right change the page: walk it by up
            // and down only
            if w.layout == Layout::Tabs && k != Key::Down {
                continue;
            }
            w.event(Event::Key(k), &ctx());
            draw(w);
            if let Some(p) = w.focus.point()
                && let Some(h) = w.nav.at(p.0, p.1)
                && !seen.contains(&h)
            {
                assert!(w.hits.find(h).is_some(), "{h:?} focused off screen");
                seen.push(h);
            }
        }
    }
    seen
}

fn every_target(w: &Wireless, radios: &[Radio]) -> Vec<Hit> {
    let mut all = Vec::new();
    for r in radios {
        all.push(Hit::Switch(*r));
        match r {
            Radio::WiFi => {
                all.push(Hit::Dock);
                for (i, n) in w.nets.iter().enumerate() {
                    if n.is_some() {
                        all.push(Hit::Net(i as u8));
                    }
                }
            }
            Radio::Bluetooth => {
                all.push(Hit::Pair);
                for (i, d) in w.devs.iter().enumerate() {
                    if d.is_some() {
                        all.push(Hit::Dev(i as u8));
                    }
                }
            }
        }
    }
    all
}

#[test]
fn every_row_on_one_page_is_reached_by_the_d_pad() {
    let mut w = Wireless::sample(Layout::OnePage);
    let seen = walk(&mut w);
    for h in every_target(&w, &[Radio::WiFi, Radio::Bluetooth]) {
        assert!(seen.contains(&h), "{h:?} out of the D-pad's reach");
    }
}

#[test]
fn every_row_of_each_tab_is_reached_by_the_d_pad_and_left_right_change_tab() {
    let mut w = Wireless::sample(Layout::Tabs);
    let seen = walk(&mut w);
    for h in every_target(&w, &[Radio::WiFi]) {
        assert!(seen.contains(&h), "Wi-Fi: {h:?} out of reach");
    }
    w.event(Event::Key(Key::Right), &ctx());
    assert_eq!(w.tab, Radio::Bluetooth);
    let seen = walk(&mut w);
    for h in every_target(&w, &[Radio::Bluetooth]) {
        assert!(seen.contains(&h), "Bluetooth: {h:?} out of reach");
    }
    w.event(Event::Key(Key::Left), &ctx());
    assert_eq!(w.tab, Radio::WiFi);
}

#[test]
fn every_row_is_reached_by_the_stylus_and_the_switches_work() {
    let mut w = Wireless::sample(Layout::OnePage);
    for h in every_target(&w, &[Radio::WiFi, Radio::Bluetooth]) {
        assert_eq!(tap_hit(&mut w, h), Reply::Redraw, "{h:?}");
        // the radios back on for the next row, and out of a pairing an
        // unpaired device's row opened
        w.wifi = true;
        w.bt = true;
        if let Hit::Dev(i) = h {
            let d = w.devs[usize::from(i)].unwrap();
            // a device of no use here says so on its row at once (R757)
            if d.kind == Kind::Other && !d.paired {
                assert!(w.failed.is_some_and(|(p, _)| p == i), "{h:?}");
            } else {
                assert_eq!(w.pairing.is_some(), !d.paired, "{h:?}");
            }
        }
        w.pairing = None;
    }
    let mut w = Wireless::sample(Layout::OnePage);
    tap_hit(&mut w, Hit::Switch(Radio::WiFi));
    assert!(!w.wifi);
    draw(&mut w);
    assert!(w.nav.find(Hit::Net(0)).is_none(), "no networks while off");
    let mut b = Wireless::sample(Layout::Tabs);
    tap_hit(&mut b, Hit::Chip(Radio::Bluetooth));
    assert_eq!(b.tab, Radio::Bluetooth);
    assert_eq!(b.softkeys(), ("Back", "Scan"));
}

#[test]
fn a_network_tapped_opens_its_details_and_again_closes_them() {
    let mut w = Wireless::sample(Layout::OnePage);
    w.open = None;
    tap_hit(&mut w, Hit::Net(4));
    assert_eq!(w.open, Some(4));
    tap_hit(&mut w, Hit::Net(4));
    assert_eq!(w.open, None);
}

#[test]
fn the_joined_and_saved_networks_come_first_then_by_signal() {
    let mut w = Wireless::sample(Layout::OnePage);
    w.open = None;
    draw(&mut w);
    let mut ys: Vec<(u16, u8)> = (0..NETS as u8)
        .filter_map(|i| w.nav.find(Hit::Net(i)).map(|r| (r.y, i)))
        .collect();
    ys.sort_unstable();
    let order: Vec<u8> = ys.iter().map(|x| x.1).collect();
    // Home (joined), Office (saved), then 3 bars (Neighbors, Fast-5G),
    // 2 (Cafe), 1 (Old router)
    assert_eq!(order, [0, 2, 1, 4, 3, 5]);
}

#[test]
fn the_back_softkey_closes() {
    let mut w = Wireless::sample(Layout::OnePage);
    assert_eq!(w.event(Event::Key(Key::SoftLeft), &ctx()), Reply::Close);
}

#[test]
fn a_network_is_judged_as_the_driver_judges_it() {
    assert_eq!(Fit::judge(Security::Wpa2, true), Fit::Joins);
    assert_eq!(Fit::judge(Security::Open, true), Fit::Joins);
    // g-only rates come first: it can't join whatever its security
    assert_eq!(Fit::judge(Security::Wpa2, false), Fit::No11b);
    assert_eq!(Fit::judge(Security::Wep, true), Fit::WepRefused);
    assert_eq!(Fit::judge(Security::Wpa, true), Fit::WpaRefused);
    // WPA3 joins (SAE and PMF, proven on the X51v 2026-12-09, R647)
    assert_eq!(Fit::judge(Security::Wpa3, true), Fit::Joins);
    assert_eq!(Fit::judge(Security::Wpa3, false), Fit::No11b);
    assert_eq!(Fit::judge(Security::Other, true), Fit::NoSuite);
}

#[test]
fn signal_bars_follow_the_strength_at_each_edge() {
    for (dbm, b) in [
        (-30, 4),
        (-55, 4),
        (-56, 3),
        (-67, 3),
        (-68, 2),
        (-75, 2),
        (-76, 1),
        (-85, 1),
        (-86, 0),
        (-120, 0),
    ] {
        assert_eq!(bars_of(dbm), b, "{dbm} dBm");
    }
}

#[test]
fn a_device_kind_comes_from_its_class() {
    // peripheral, keyboard; keyboard and pointer; pointer
    assert_eq!(Kind::from_class(0x00_0540), Kind::Keyboard);
    assert_eq!(Kind::from_class(0x00_05C0), Kind::Keyboard);
    assert_eq!(Kind::from_class(0x00_0580), Kind::Mouse);
    // a joystick (peripheral, no keyboard or pointer) has no profile here
    assert_eq!(Kind::from_class(0x00_0504), Kind::Other);
    // audio: headset (with the service bits set), headphones, car audio
    assert_eq!(Kind::from_class(0x24_0404), Kind::Headset);
    assert_eq!(Kind::from_class(0x24_0418), Kind::Headset);
    assert_eq!(Kind::from_class(0x24_0420), Kind::Headset);
    // audio's microphone, a phone, a computer
    assert_eq!(Kind::from_class(0x00_0410), Kind::Other);
    assert_eq!(Kind::from_class(0x5A_020C), Kind::Other);
    assert_eq!(Kind::from_class(0x10_010C), Kind::Other);
}

#[test]
fn a_scan_merges_access_points_by_name_and_keeps_the_strongest() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    w.heard(Net::new(b"Home", 2, Security::Wpa2, Fit::No11b));
    w.heard(Net::new(b"Home", 3, Security::Wpa2, Fit::Joins));
    w.heard(Net::new(b"Home", 1, Security::Wpa2, Fit::No11b));
    w.heard(Net::new(b"", 4, Security::Open, Fit::Joins));
    let nets: Vec<_> = w.nets().collect();
    assert_eq!(nets.len(), 1, "one row a name, the hidden passed over");
    assert_eq!((nets[0].bars, nets[0].fit), (3, Fit::Joins));
}

#[test]
fn a_new_scan_forgets_what_moved_away_but_keeps_the_saved_and_joined() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    w.heard(Net::new(b"Home", 4, Security::Wpa2, Fit::Joins));
    w.heard(Net::new(b"Office", 2, Security::Wpa2, Fit::Joins));
    w.heard(Net::new(b"Cafe", 2, Security::Open, Fit::Joins));
    w.joined(b"Home", 9 * 60 + 12);
    w.joined(b"Office", 13 * 60);
    w.joined(b"Home", 14 * 60);
    let home = w.nets().find(|n| n.name() == b"Home").copied().unwrap();
    assert!(home.joined && home.saved);
    assert_eq!(home.since, Some(14 * 60), "joined again: the new time");
    w.scan_begins();
    let left: Vec<&[u8]> = w.nets().map(|n| n.name()).collect();
    assert_eq!(left, [&b"Home"[..], &b"Office"[..]]);
    w.joined(b"", 15 * 60);
    assert!(w.nets().all(|n| !n.joined && n.since.is_none() && n.saved));
}

#[test]
fn a_full_list_gives_way_only_to_a_stronger_network() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    for i in 0..NETS as u8 {
        let mut net = Net::new(&[b'A' + i], 2, Security::Wpa2, Fit::Joins);
        net.saved = i == 0;
        w.heard(net);
    }
    w.heard(Net::new(b"weak", 1, Security::Wpa2, Fit::Joins));
    assert!(w.nets().all(|n| n.name() != b"weak"));
    w.heard(Net::new(b"strong", 4, Security::Wpa2, Fit::Joins));
    assert!(w.nets().any(|n| n.name() == b"strong"));
    assert!(w.nets().any(|n| n.name() == b"A"), "the saved one stays");
    assert_eq!(w.nets().count(), NETS);
}

#[test]
fn devices_merge_by_name_and_a_full_list_keeps_the_paired() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    w.found(Dev::new(
        b"Keys",
        Kind::from_class(0x540),
        true,
        false,
        Some(70),
    ));
    w.found(Dev::new(b"Keys", Kind::Keyboard, false, true, None));
    let d = w.devs().next().copied().unwrap();
    assert!(d.paired && d.connected, "pairing isn't lost by an inquiry");
    assert_eq!(d.battery, Some(70), "the battery kept until a new one");
    for i in 0..DEVS as u8 {
        w.found(Dev::new(&[b'a' + i], Kind::Other, false, false, None));
    }
    assert!(w.devs().any(|d| d.name() == b"Keys"));
    assert_eq!(w.devs().count(), DEVS);
}

/// R754 (the owner, kit os-0025: "its not seeing my headset it keeps only
/// seeing an unamed device"; "the bt app doesnt cleanly forget previously
/// selected devices"): unnamed devices are rows of their own, and a search
/// seeing a paired headset leaves the paired row's number as it is.
#[test]
fn rows_match_by_number_and_a_search_never_renumbers_a_paired_row() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    let mut a50 = Dev::new(b"Headset", Kind::Headset, true, false, None);
    a50.id = 0x81;
    w.found(a50);
    // a search finds it by name with its own number
    let mut seen = Dev::new(b"Headset", Kind::Headset, false, false, None);
    seen.id = 3;
    w.found(seen);
    let d = w.devs().find(|d| d.name() == b"Headset").copied().unwrap();
    assert!(d.paired);
    assert_eq!(
        d.id, 0x81,
        "CONNECT on the paired row asks for the kept device"
    );
    // two unnamed devices are two rows
    for id in [4u8, 5] {
        let mut u = Dev::new(b"", Kind::Other, false, false, None);
        u.id = id;
        w.found(u);
    }
    assert_eq!(w.devs().filter(|d| d.name().is_empty()).count(), 2);
    // the same unnamed device seen again stays one row
    let mut u = Dev::new(b"", Kind::Other, false, false, None);
    u.id = 4;
    w.found(u);
    assert_eq!(w.devs().filter(|d| d.name().is_empty()).count(), 2);
}

#[test]
fn every_new_reason_is_drawn_without_a_panic() {
    let mut w = Wireless::new(Layout::OnePage, true, true);
    for (i, sec) in [Security::Wpa, Security::Wpa3, Security::Other]
        .into_iter()
        .enumerate()
    {
        w.heard(Net::new(
            &[b'N', b'0' + i as u8],
            3,
            sec,
            Fit::judge(sec, true),
        ));
    }
    for i in 0..3u8 {
        w.open = Some(i);
        draw(&mut w);
    }
}

/// The Bluetooth page of layout B with an unpaired keyboard added
/// (place 4): the sample's travel mouse is 2, the car stereo 3.
fn bt_page() -> Wireless {
    let mut w = Wireless::sample(Layout::Tabs);
    w.show_tab(Radio::Bluetooth);
    w.found(Dev::new(b"Pocket keys", Kind::Keyboard, false, false, None));
    w
}

/// Every target the D-pad reaches on the pairing page, by all four ways.
fn walk_all(w: &mut Wireless) -> Vec<Hit> {
    draw(w);
    let mut seen = Vec::new();
    let mut s = 7u32;
    for _ in 0..400 {
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let k = [Key::Up, Key::Down, Key::Left, Key::Right][(s >> 16) as usize % 4];
        w.event(Event::Key(k), &ctx());
        draw(w);
        if let Some(p) = w.focus.point()
            && let Some(h) = w.nav.at(p.0, p.1)
            && !seen.contains(&h)
        {
            assert!(w.hits.find(h).is_some(), "{h:?} focused off screen");
            seen.push(h);
        }
    }
    seen
}

fn stage(w: &Wireless) -> pair::Stage {
    w.pairing().expect("pairing").2
}

#[test]
fn a_keyboard_pairs_through_the_notice_and_a_fresh_pin_each_try() {
    let mut w = bt_page();
    tap_hit(&mut w, Hit::Dev(4));
    assert_eq!(stage(&w), pair::Stage::Notice);
    assert_eq!(w.softkeys(), ("Back", ""));
    // the D-pad and the stylus both reach both keys
    let seen = walk_all(&mut w);
    for k in [PairKey::Cancel, PairKey::Continue] {
        assert!(seen.contains(&Hit::PairKey(k)), "{k:?}");
    }
    // no fresh bytes yet: it waits on the notice
    tap_hit(&mut w, Hit::PairKey(PairKey::Continue));
    assert_eq!(stage(&w), pair::Stage::Notice);
    w.random([7; 32]);
    tap_hit(&mut w, Hit::PairKey(PairKey::Continue));
    assert_eq!(stage(&w), pair::Stage::Typing);
    let first = w.pairing().unwrap().1.to_vec();
    assert_eq!(first.len(), 16);
    w.pair_result(PairResult::WrongPin);
    assert_eq!(stage(&w), pair::Stage::Failed(pair::Why::WrongPin));
    // the next try waits for new bytes too, then has a new PIN
    tap_hit(&mut w, Hit::PairKey(PairKey::Again));
    assert_eq!(stage(&w), pair::Stage::Failed(pair::Why::WrongPin));
    w.random([93; 32]);
    tap_hit(&mut w, Hit::PairKey(PairKey::Again));
    assert_eq!(stage(&w), pair::Stage::Typing);
    assert_ne!(w.pairing().unwrap().1, &first[..]);
    w.pair_result(PairResult::Paired);
    assert_eq!(stage(&w), pair::Stage::Paired);
    assert!(w.devs[4].unwrap().paired);
    assert_eq!(w.softkeys(), ("Back", "Done"));
    tap_hit(&mut w, Hit::PairKey(PairKey::Done));
    assert!(w.pairing().is_none());
    assert_eq!(w.softkeys(), ("Back", "Scan"));
}

#[test]
fn a_mouse_tries_the_fixed_pins_then_the_owner_types_its_own() {
    let mut w = bt_page();
    // one tap: it tries the first PIN at once, the notice kept up (R725)
    tap_hit(&mut w, Hit::Dev(2));
    assert_eq!(stage(&w), pair::Stage::Trying(0));
    draw(&mut w);
    assert!(
        w.nav.find(Hit::PairKey(PairKey::Continue)).is_none(),
        "no notice to tap past"
    );
    assert_eq!(w.pairing().unwrap().1, b"0000");
    // on its own row, with CANCEL beside it and the list kept (R757: the
    // owner, os-0025: "no buttons that make me feel like i have any
    // control over it")
    assert!(shows(&mut w, b"Pairing: trying its PIN, 1 of 4"));
    assert!(w.nav.find(Hit::PairKey(PairKey::Cancel)).is_some());
    assert!(w.nav.find(Hit::Pair).is_some(), "the list kept under it");
    for _ in 0..4 {
        w.pair_result(PairResult::WrongPin);
    }
    assert_eq!(stage(&w), pair::Stage::AskPin);
    assert!(w.pairing().unwrap().1.is_empty(), "nothing sent yet");
    // every key of the pad by the D-pad, left and right included
    let seen = walk_all(&mut w);
    for d in b"0123456789" {
        assert!(
            seen.contains(&Hit::PairKey(PairKey::Digit(*d))),
            "{}",
            *d as char
        );
    }
    for k in [PairKey::Erase, PairKey::Cancel, PairKey::Send] {
        assert!(seen.contains(&Hit::PairKey(k)), "{k:?}");
    }
    // by the stylus: 1, 2, 9, DEL, 3, then PAIR
    for k in *b"129" {
        tap_hit(&mut w, Hit::PairKey(PairKey::Digit(k)));
    }
    tap_hit(&mut w, Hit::PairKey(PairKey::Erase));
    tap_hit(&mut w, Hit::PairKey(PairKey::Digit(b'3')));
    assert!(w.pairing().unwrap().1.is_empty());
    tap_hit(&mut w, Hit::PairKey(PairKey::Send));
    assert_eq!(w.pairing().unwrap().1, b"123");
    w.pair_result(PairResult::TimedOut);
    // over: said on its row with what to do, PAIR there to try again
    assert!(w.pairing().is_none());
    assert!(shows(&mut w, b"Couldn't pair: set it to pair, tap PAIR"));
    assert!(!w.devs[2].unwrap().paired);
}

#[test]
fn the_softkey_cancels_then_goes_back_and_other_devices_are_refused() {
    let mut w = bt_page();
    // a keyboard's pairing (its page): Cancel, then Done
    tap_hit(&mut w, Hit::Dev(4));
    w.event(Event::Key(Key::SoftLeft), &ctx());
    assert_eq!(stage(&w), pair::Stage::Failed(pair::Why::Cancelled));
    w.event(Event::Key(Key::SoftRight), &ctx());
    assert!(w.pairing().is_none());
    // a mouse's, on its row: Cancel and it is over, the row as it was
    tap_hit(&mut w, Hit::Dev(2));
    assert_eq!(w.softkeys(), ("Back", ""));
    w.event(Event::Key(Key::SoftLeft), &ctx());
    assert!(w.pairing().is_none() && w.failed.is_none());
    assert!(shows(&mut w, b"Mouse: tap PAIR to use it"));
    // a device with no profile here: refused on its own row, the list
    // kept (R757: no page to dismiss)
    tap_hit(&mut w, Hit::Dev(3));
    assert!(w.pairing().is_none());
    assert_eq!(w.failed, Some((3, pair::Why::NotOffered)));
    assert!(shows(&mut w, b"Can't pair: no use for it here yet"));
    // a paired device's row starts nothing
    tap_hit(&mut w, Hit::Dev(0));
    assert!(w.pairing().is_none());
}

#[test]
fn pairing_holds_left_and_right_on_layout_b() {
    let mut w = bt_page();
    tap_hit(&mut w, Hit::Dev(2));
    for _ in 0..6 {
        w.event(Event::Key(Key::Left), &ctx());
    }
    assert_eq!(w.tab, Radio::Bluetooth);
    // and layout A's one page shows the switch above the pairing
    let mut a = Wireless::sample(Layout::OnePage);
    a.start_pairing(2);
    draw(&mut a);
    assert!(a.nav.find(Hit::Switch(Radio::Bluetooth)).is_some());
    assert!(a.nav.find(Hit::PairKey(PairKey::Cancel)).is_some());
}

mod pairing {
    use crate::Kind;
    use crate::pair::{FIXED, Flow, MAX_PIN, NOTICE, Stage, Why};

    fn bytes(seed: u8) -> [u8; 32] {
        core::array::from_fn(|i| (i as u8).wrapping_mul(37).wrapping_add(seed))
    }

    #[test]
    fn the_notice_comes_first_and_is_the_owners_words() {
        assert!(NOTICE.starts_with("Pair somewhere private."));
        assert!(NOTICE.ends_with("your typing, your passwords and your voice calls."));
        for k in [Kind::Keyboard, Kind::Mouse, Kind::Headset] {
            assert_eq!(Flow::new(k).stage(), Stage::Notice);
        }
        let other = Flow::new(Kind::Other);
        assert_eq!(other.stage(), Stage::Failed(Why::NotOffered));
    }

    #[test]
    fn a_keyboard_gets_sixteen_fresh_digits_each_try() {
        let mut f = Flow::new(Kind::Keyboard);
        f.proceed(&bytes(1));
        assert_eq!(f.stage(), Stage::Typing);
        let first: std::vec::Vec<u8> = f.pin().to_vec();
        assert_eq!(first.len(), MAX_PIN);
        assert!(first.iter().all(u8::is_ascii_digit));
        assert_eq!(f.groups().concat(), first);
        f.wrong_pin();
        assert_eq!(f.stage(), Stage::Failed(Why::WrongPin));
        f.proceed(&bytes(2));
        assert_eq!(f.stage(), Stage::Typing);
        assert_ne!(f.pin(), &first[..]);
        f.paired();
        assert_eq!(f.stage(), Stage::Paired);
        // over: nothing moves it
        f.cancel();
        f.timed_out();
        assert_eq!(f.stage(), Stage::Paired);
    }

    #[test]
    fn digits_are_even_and_high_bytes_passed_over() {
        // bytes 250-255 are passed over, the rest give their last digit
        let mut r = [255u8; 32];
        for (i, b) in r.iter_mut().enumerate().skip(10) {
            *b = (i as u8 % 20) * 10 + 3;
        }
        let mut f = Flow::new(Kind::Keyboard);
        f.proceed(&r);
        assert_eq!(f.pin(), b"3333333333333333");
        // all 32 high: still 16 digits
        let mut f = Flow::new(Kind::Keyboard);
        f.proceed(&[251; 32]);
        assert_eq!(f.pin(), b"1111111111111111");
        // across every byte value under 250, each digit 25 times
        let mut count = [0u32; 10];
        for b in 0u8..250 {
            let mut f = Flow::new(Kind::Keyboard);
            f.proceed(&[b; 32]);
            count[usize::from(f.pin()[0] - b'0')] += 1;
        }
        assert!(count.iter().all(|&c| c == 25));
    }

    #[test]
    fn a_headset_tries_the_fixed_pins_then_asks() {
        let mut f = Flow::new(Kind::Headset);
        f.proceed(&bytes(0));
        for (i, p) in FIXED.iter().enumerate() {
            assert_eq!(f.stage(), Stage::Trying(i as u8));
            assert_eq!(f.pin(), *p);
            f.wrong_pin();
        }
        assert_eq!(f.stage(), Stage::AskPin);
        assert!(!f.ready());
        for d in b"98x76" {
            f.digit(*d);
        }
        f.erase();
        assert_eq!(f.pin(), b"987");
        assert!(f.ready());
        for _ in 0..20 {
            f.digit(b'5');
        }
        assert_eq!(f.pin().len(), MAX_PIN);
        f.paired();
        assert_eq!(f.stage(), Stage::Paired);
    }

    #[test]
    fn a_mouse_pairs_on_its_first_pin_and_cancel_and_timeout_end_it() {
        let mut f = Flow::new(Kind::Mouse);
        f.proceed(&bytes(0));
        assert_eq!(f.pin(), b"0000");
        f.paired();
        assert_eq!(f.stage(), Stage::Paired);
        let mut f = Flow::new(Kind::Headset);
        f.cancel();
        assert_eq!(f.stage(), Stage::Failed(Why::Cancelled));
        let mut f = Flow::new(Kind::Headset);
        f.proceed(&bytes(0));
        f.timed_out();
        assert_eq!(f.stage(), Stage::Failed(Why::TimedOut));
        // a pairing never reported before the PIN stage
        let mut f = Flow::new(Kind::Keyboard);
        f.paired();
        assert_eq!(f.stage(), Stage::Notice);
    }
}

/// The radio service's word for a device (R667's link).
fn found(id: u8, name: &[u8], kind: radio::Kind) -> radio::Note {
    let mut n = [0u8; 32];
    n[..name.len()].copy_from_slice(name);
    radio::Note::Found {
        id,
        name: n,
        len: name.len() as u8,
        kind,
        paired: false,
        connected: false,
    }
}

fn asks(w: &mut Wireless) -> Vec<radio::Ask> {
    core::iter::from_fn(|| w.radio_ask()).collect()
}

#[test]
fn find_switches_bluetooth_on_then_searches() {
    let mut w = Wireless::new(Layout::Tabs, false, false);
    w.show_tab(Radio::Bluetooth);
    w.key(Key::SoftRight);
    assert_eq!(asks(&mut w), [radio::Ask::Power(true), radio::Ask::Search]);
    assert!(w.searching());
    w.radio_note(radio::Note::SearchDone);
    assert!(!w.searching());
    // nothing asked twice
    assert!(w.radio_ask().is_none());
}

#[test]
fn a_keyboard_pairs_with_a_fresh_pin_and_a_new_one_after_a_wrong_one() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    w.radio_note(found(3, b"Keys", radio::Kind::Keyboard));
    let i = w
        .devs
        .iter()
        .position(|d| d.is_some_and(|d| d.id == 3))
        .unwrap() as u8;
    w.start_pairing(i);
    // the generator's bytes asked as the notice shows; no PIN before them
    assert_eq!(asks(&mut w), [radio::Ask::Random]);
    w.pair_key(PairKey::Continue);
    assert!(asks(&mut w).is_empty());
    w.radio_note(radio::Note::Random([7; 32]));
    w.pair_key(PairKey::Continue);
    let a = asks(&mut w);
    let [radio::Ask::Pair { id: 3, pin, len }] = a[..] else {
        panic!("{a:?}")
    };
    let first = pin;
    assert_eq!(usize::from(len), pair::MAX_PIN);
    assert!(pin[..usize::from(len)].iter().all(u8::is_ascii_digit));
    // the PIN refused: a new one comes from new bytes, never the old
    w.radio_note(radio::Note::WrongPin);
    assert_eq!(asks(&mut w), [radio::Ask::Random]);
    w.radio_note(radio::Note::Random([9; 32]));
    w.pair_key(PairKey::Again);
    let a = asks(&mut w);
    let [radio::Ask::Pair { id: 3, pin, .. }] = a[..] else {
        panic!("{a:?}")
    };
    assert_ne!(pin, first);
    w.radio_note(radio::Note::Paired);
    assert_eq!(w.pairing().map(|p| p.2), Some(pair::Stage::Paired));
    assert!(w.devs[usize::from(i)].is_some_and(|d| d.paired));
}

#[test]
fn a_headset_tries_each_fixed_pin_once_then_the_owners() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    w.radio_note(found(1, b"A50", radio::Kind::Headset));
    w.start_pairing(0);
    w.pair_key(PairKey::Continue);
    for want in pair::FIXED {
        let a = asks(&mut w);
        let [radio::Ask::Pair { id: 1, pin, len }] = a[..] else {
            panic!("{a:?}")
        };
        assert_eq!(&pin[..usize::from(len)], want);
        w.radio_note(radio::Note::WrongPin);
    }
    // the owner's own: nothing sent until PAIR
    w.pair_key(PairKey::Digit(b'4'));
    w.pair_key(PairKey::Digit(b'2'));
    assert!(asks(&mut w).is_empty());
    w.pair_key(PairKey::Send);
    let a = asks(&mut w);
    let [radio::Ask::Pair { pin, len, .. }] = a[..] else {
        panic!("{a:?}")
    };
    assert_eq!(&pin[..usize::from(len)], b"42");
    w.pair_key(PairKey::Cancel);
    assert_eq!(asks(&mut w), [radio::Ask::Stop]);
}

#[test]
fn a_device_the_service_never_named_is_never_paged() {
    let mut w = Wireless::sample(Layout::Tabs);
    let i = w
        .devs
        .iter()
        .position(|d| d.is_some_and(|d| !d.paired && d.kind == Kind::Mouse))
        .unwrap();
    w.start_pairing(i as u8);
    w.pair_key(PairKey::Continue);
    assert!(
        asks(&mut w)
            .iter()
            .all(|a| !matches!(a, radio::Ask::Pair { .. }))
    );
}

/// emu-today-btpair (2026-12-10): the emulator froze after the switch
/// powered the radio up from the OS's Wireless: the page with the radio on
/// and nothing found drawn and walked, every step bounded.
#[test]
fn the_radio_switched_on_with_nothing_found_draws_and_walks() {
    let mut w = Wireless::new(Layout::Tabs, false, false);
    w.show_tab(Radio::Bluetooth);
    draw(&mut w);
    let _ = tap_hit(&mut w, Hit::Switch(Radio::Bluetooth));
    w.radio_note(rp_app::radio::Note::Radios {
        wifi: false,
        bt: true,
    });
    for k in [Key::Down, Key::Down, Key::Up, Key::Left, Key::Right] {
        draw(&mut w);
        w.event(Event::Key(k), &ctx());
    }
    draw(&mut w);
    assert!(w.spot(Hit::Pair).is_some());
}

fn net_note(name: &[u8], dbm: i8, lock: radio::Lock, saved: bool) -> radio::Note {
    let mut n = [0u8; 32];
    n[..name.len()].copy_from_slice(name);
    radio::Note::Net {
        name: n,
        len: name.len() as u8,
        dbm,
        lock,
        b_joins: true,
        saved,
    }
}

/// R681: the switch asks the OS to power Wi-Fi and listen; the networks
/// it hears fill the list (merged by name, the strongest signal kept); the
/// saved one joined shows its address; LEAVE on it asks to leave, and the
/// switch off asks for power off and clears the join.
#[test]
fn wifi_switch_scans_joins_and_leaves_through_the_os() {
    let mut w = Wireless::new(Layout::Tabs, false, false);
    w.tap(Hit::Switch(Radio::WiFi));
    assert_eq!(asks(&mut w), [radio::Ask::WifiPower(true)]);
    assert!(w.scanning);
    w.radio_note(net_note(b"Home", -70, radio::Lock::Wpa3, true));
    w.radio_note(net_note(b"Home", -50, radio::Lock::Wpa3, true));
    w.radio_note(net_note(b"Cafe", -80, radio::Lock::Open, false));
    w.radio_note(net_note(b"Old", -60, radio::Lock::Wep, false));
    w.radio_note(radio::Note::ScanDone);
    assert!(!w.scanning);
    let home = w.nets().find(|n| n.name() == b"Home").copied().unwrap();
    assert_eq!((home.bars, home.saved, home.fit), (4, true, Fit::Joins));
    let old = w.nets().find(|n| n.name() == b"Old").unwrap();
    assert_eq!(old.fit, Fit::WepRefused);
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Home");
    w.radio_note(radio::Note::WifiJoined {
        name,
        len: 4,
        addr: [192, 168, 1, 114],
    });
    let i = w
        .nets
        .iter()
        .position(|n| n.is_some_and(|n| n.joined))
        .unwrap() as u8;
    assert_eq!(w.addr, Some([192, 168, 1, 114]));
    // an open network's JOIN joins it at once, no password asked;
    // LEAVE on the joined network's details
    let cafe = w
        .nets
        .iter()
        .position(|n| n.is_some_and(|n| n.name() == b"Cafe"))
        .unwrap() as u8;
    w.tap(Hit::NetKey(cafe));
    let a = asks(&mut w);
    let [
        radio::Ask::WifiSave {
            name,
            len: 4,
            plen: 0,
            ..
        },
    ] = a[..]
    else {
        panic!("{a:?}")
    };
    assert_eq!(&name[..4], b"Cafe");
    // the WEP network has nothing to press: the details say why
    let old_i = w
        .nets
        .iter()
        .position(|n| n.is_some_and(|n| n.name() == b"Old"))
        .unwrap() as u8;
    w.tap(Hit::NetKey(old_i));
    assert!(asks(&mut w).is_empty());
    w.tap(Hit::NetKey(i));
    assert_eq!(asks(&mut w), [radio::Ask::WifiLeave]);
    w.radio_note(radio::Note::WifiLeft);
    assert!(w.nets().all(|n| !n.joined));
    assert!(w.nets().any(|n| n.name() == b"Home" && n.saved));
    w.tap(Hit::Switch(Radio::WiFi));
    assert_eq!(asks(&mut w), [radio::Ask::WifiPower(false)]);
}

/// A join the scan never named (joined straight from the saved channel)
/// still shows as a saved, joined row.
#[test]
fn a_join_before_its_beacon_is_listed() {
    let mut w = Wireless::new(Layout::Tabs, true, false);
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Home");
    w.radio_note(radio::Note::WifiJoined {
        name,
        len: 4,
        addr: [10, 0, 0, 2],
    });
    assert!(w.nets().any(|n| n.name() == b"Home" && n.joined && n.saved));
}

/// M6: a paired headset tapped asks the OS to connect it (shown
/// connecting until the OS's word), its row then offers TEST (the chime in
/// it), and tapped again lets it go.
#[test]
fn a_paired_headset_connects_tests_and_lets_go_through_the_os() {
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    // the page looks by itself as it opens, nothing connected (R725)
    assert_eq!(asks(&mut w), [radio::Ask::Search]);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let found = |connected| radio::Note::Found {
        id: 0x80,
        name,
        len: 3,
        kind: radio::Kind::Headset,
        paired: true,
        connected,
    };
    w.radio_note(found(false));
    let i = (0..DEVS as u8)
        .find(|&i| w.dev(i).is_some_and(|d| d.name() == b"A50"))
        .unwrap();
    // a tap connects a paired headset, its keys opening under it (kit
    // os-0041: "no clear cut way to connect my headset"); CONNECT and
    // FORGET among them
    tap_hit(&mut w, Hit::Dev(i));
    assert_eq!(
        asks(&mut w),
        [radio::Ask::Connect(0x80)],
        "one tap connects it"
    );
    assert_eq!(w.dev_open, Some(i));
    // the connection didn't come: the row's word back, CONNECT again
    w.radio_note(found(false));
    let reach = walk(&mut w);
    assert!(
        reach.contains(&Hit::DevLink(i)),
        "CONNECT out of the D-pad's reach"
    );
    assert!(
        reach.contains(&Hit::DevForget(i)),
        "FORGET out of the D-pad's reach"
    );
    tap_hit(&mut w, Hit::DevLink(i));
    assert_eq!(asks(&mut w), [radio::Ask::Connect(0x80)]);
    assert_eq!(w.connecting, Some(0x80));
    // TEST is there before it connects too (it connects first: the
    // owner, 2026-12-11), so the D-pad's walk below finds it either way
    draw(&mut w);
    assert!(
        w.hits.find(Hit::DevTest(i)).is_some(),
        "TEST on a paired headset"
    );
    w.radio_note(found(true));
    assert_eq!(w.connecting, None);
    // the D-pad reaches TEST too (the owner's rule: every screen by both)
    assert!(
        walk(&mut w).contains(&Hit::DevTest(i)),
        "TEST out of the D-pad's reach"
    );
    let _ = asks(&mut w);
    tap_hit(&mut w, Hit::DevTest(i));
    assert_eq!(asks(&mut w), [radio::Ask::TestSound]);
    tap_hit(&mut w, Hit::DevLink(i));
    assert_eq!(asks(&mut w), [radio::Ask::Disconnect(0x80)]);
}

/// The owner, 2026-12-11: a key that plays a chime in the headset. TEST
/// on a paired headset not yet connected connects it, then the chime once
/// the OS says it is; nothing if the connection didn't come.
#[test]
fn test_on_a_paired_headset_connects_then_chimes() {
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let found = |connected| radio::Note::Found {
        id: 0x80,
        name,
        len: 3,
        kind: radio::Kind::Headset,
        paired: true,
        connected,
    };
    w.radio_note(found(false));
    let i = (0..DEVS as u8).find(|&i| w.dev(i).is_some()).unwrap();
    tap_hit(&mut w, Hit::Dev(i));
    let reach = walk(&mut w);
    assert!(
        reach.contains(&Hit::DevTest(i)),
        "TEST out of the D-pad's reach"
    );
    let _ = asks(&mut w);
    tap_hit(&mut w, Hit::DevTest(i));
    assert_eq!(asks(&mut w), [radio::Ask::Connect(0x80)]);
    w.radio_note(found(true));
    assert_eq!(asks(&mut w), [radio::Ask::TestSound]);
    // a connection that didn't come plays nothing
    w.radio_note(found(false));
    draw(&mut w);
    tap_hit(&mut w, Hit::DevTest(i));
    assert_eq!(asks(&mut w), [radio::Ask::Connect(0x80)]);
    w.radio_note(found(false));
    assert!(asks(&mut w).is_empty(), "no chime without the connection");
}

/// A headset's services (Windows Mobile's Services tab): its buttons'
/// switch under it, by stylus and D-pad, asks the OS to keep it with the
/// bond; the OS's word on it shows, a later Found note leaving it as it is;
/// a controller has no such row.
#[test]
fn a_headset_s_buttons_are_switched_off_and_on_through_the_os() {
    let says = |w: &mut Wireless, words: &[u8]| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *w, &mut f, &ctx());
        f.cmds()
            .any(|c| matches!(*c, Cmd::Text { text, .. } if f.text_of(text) == words))
    };
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let found = radio::Note::Found {
        id: 0x80,
        name,
        len: 3,
        kind: radio::Kind::Headset,
        paired: true,
        connected: true,
    };
    w.radio_note(found);
    w.radio_note(radio::Note::Services { id: 0x80, off: 0 });
    let i = (0..DEVS as u8).find(|&i| w.dev(i).is_some()).unwrap();
    tap_hit(&mut w, Hit::Dev(i));
    assert!(
        walk(&mut w).contains(&Hit::DevButtons(i)),
        "the switch out of the D-pad's reach"
    );
    assert!(says(&mut w, b"Its buttons play, pause and skip"));
    let _ = asks(&mut w);
    tap_hit(&mut w, Hit::DevButtons(i));
    assert_eq!(
        asks(&mut w),
        [radio::Ask::Services {
            id: 0x80,
            off: radio::BUTTONS_OFF
        }]
    );
    assert!(says(&mut w, b"Its buttons do nothing here"));
    // the OS's word, then a connection's Found: still off
    w.radio_note(radio::Note::Services {
        id: 0x80,
        off: radio::BUTTONS_OFF,
    });
    w.radio_note(found);
    assert_eq!(w.dev(i).unwrap().off, radio::BUTTONS_OFF);
    tap_hit(&mut w, Hit::DevButtons(i));
    assert_eq!(asks(&mut w), [radio::Ask::Services { id: 0x80, off: 0 }]);
    // a controller: no buttons switch
    let mut c = Wireless::new(Layout::Tabs, false, true);
    c.show_tab(Radio::Bluetooth);
    c.radio_note(radio::Note::Found {
        id: 0x80,
        name,
        len: 3,
        kind: radio::Kind::Controller,
        paired: true,
        connected: true,
    });
    let k = (0..DEVS as u8).find(|&k| c.dev(k).is_some()).unwrap();
    tap_hit(&mut c, Hit::Dev(k));
    assert!(!walk(&mut c).contains(&Hit::DevButtons(k)));
}

/// Windows Mobile's Display Name: RENAME under an open paired device types
/// its name in the row, DONE (or SAVE) shows it at once and asks the OS to
/// keep it with the bond; Cancel keeps the old one, an empty name too; a
/// name its search answered in UTF-8 loses a whole character to Delete.
#[test]
fn a_paired_device_is_renamed_through_the_os() {
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    let note = |id: u8, n: &[u8]| {
        let mut name = [0u8; 32];
        name[..n.len()].copy_from_slice(n);
        radio::Note::Found {
            id,
            name,
            len: n.len() as u8,
            kind: radio::Kind::Controller,
            paired: true,
            connected: false,
        }
    };
    w.radio_note(note(0x81, "PS4 é".as_bytes()));
    w.radio_note(radio::Note::SearchDone);
    let at =
        |w: &Wireless, n: &[u8]| (0..DEVS as u8).find(|&i| w.dev(i).is_some_and(|d| d.name() == n));
    let ps4 = at(&w, "PS4 é".as_bytes()).unwrap();
    draw(&mut w);
    assert!(
        w.hits.find(Hit::DevRename(ps4)).is_none(),
        "only once the row is open"
    );
    tap_hit(&mut w, Hit::Dev(ps4));
    assert!(
        walk(&mut w).contains(&Hit::DevRename(ps4)),
        "the D-pad reaches RENAME"
    );
    let _ = asks(&mut w);
    // Cancel: nothing asked, the old name kept
    tap_hit(&mut w, Hit::DevRename(ps4));
    assert!(w.keyboard().is_some(), "the keyboard up to type");
    let _ = w.event(Event::Char('x'), &ctx());
    let _ = w.key(Key::SoftLeft);
    assert!(w.keyboard().is_none() && asks(&mut w).is_empty());
    assert!(at(&w, "PS4 é".as_bytes()).is_some());
    // Delete takes the whole é, then typed and DONE
    tap_hit(&mut w, Hit::DevRename(ps4));
    let _ = w.event(Event::Delete, &ctx());
    let _ = w.event(Event::Delete, &ctx());
    for &c in b"Pad" {
        let _ = w.event(Event::Char(char::from(c)), &ctx());
    }
    assert!(shows(&mut w, b"PS4Pad_"), "typed in its row");
    let _ = w.event(Event::Done, &ctx());
    let mut want = [0u8; 32];
    want[..6].copy_from_slice(b"PS4Pad");
    assert_eq!(
        asks(&mut w),
        [radio::Ask::Rename {
            id: 0x81,
            name: want,
            len: 6
        }]
    );
    assert!(at(&w, b"PS4Pad").is_some(), "shown at once");
    // the OS's row with it changes nothing more
    w.radio_note(note(0x81, b"PS4Pad"));
    assert!(at(&w, b"PS4Pad").is_some() && at(&w, "PS4 é".as_bytes()).is_none());
    // an empty name keeps the old one
    tap_hit(&mut w, Hit::DevRename(ps4));
    for _ in 0..10 {
        let _ = w.event(Event::Delete, &ctx());
    }
    tap_hit(&mut w, Hit::DevRename(ps4));
    assert!(asks(&mut w).is_empty() && at(&w, b"PS4Pad").is_some());
}

/// The owner, 2026-12-11: "there is no way to remove bt devices from being
/// paired". FORGET under an open paired device asks the OS to forget it;
/// the OS's word drops the paired rows, and the ones left come again.
#[test]
fn a_paired_device_is_forgotten_through_the_os() {
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    let note = |id: u8, n: &[u8], kind| {
        let mut name = [0u8; 32];
        name[..n.len()].copy_from_slice(n);
        radio::Note::Found {
            id,
            name,
            len: n.len() as u8,
            kind,
            paired: true,
            connected: false,
        }
    };
    w.radio_note(note(0x80, b"A50", radio::Kind::Headset));
    w.radio_note(note(0x81, b"PS4", radio::Kind::Controller));
    let at =
        |w: &Wireless, n: &[u8]| (0..DEVS as u8).find(|&i| w.dev(i).is_some_and(|d| d.name() == n));
    let ps4 = at(&w, b"PS4").unwrap();
    draw(&mut w);
    assert!(
        w.hits.find(Hit::DevForget(ps4)).is_none(),
        "FORGET only once the row is open"
    );
    tap_hit(&mut w, Hit::Dev(ps4));
    draw(&mut w);
    assert!(
        w.hits.find(Hit::DevLink(ps4)).is_none(),
        "a controller connects by itself"
    );
    // connected, it can be let go of and stays paired (R804, os-0038)
    let on = |c| match note(0x81, b"PS4", radio::Kind::Controller) {
        radio::Note::Found {
            id,
            name,
            len,
            kind,
            paired,
            ..
        } => radio::Note::Found {
            id,
            name,
            len,
            kind,
            paired,
            connected: c,
        },
        n => n,
    };
    w.radio_note(on(true));
    let reach = walk(&mut w);
    assert!(reach.contains(&Hit::DevLink(ps4)) && !reach.contains(&Hit::DevTest(ps4)));
    let _ = asks(&mut w);
    tap_hit(&mut w, Hit::DevLink(ps4));
    assert_eq!(asks(&mut w), [radio::Ask::Disconnect(0x81)]);
    w.radio_note(on(false));
    let _ = asks(&mut w);
    // asked once more first (R757), KEEP backs out
    tap_hit(&mut w, Hit::DevForget(ps4));
    assert!(asks(&mut w).is_empty(), "one tap never forgets");
    assert!(shows(&mut w, b"Sure? You'd pair it again to use it"));
    tap_hit(&mut w, Hit::DevKeep(ps4));
    assert!(!shows(&mut w, b"Sure? You'd pair it again to use it"));
    // (the look the page began as it opened is over)
    w.radio_note(radio::Note::SearchDone);
    tap_hit(&mut w, Hit::DevForget(ps4));
    tap_hit(&mut w, Hit::DevForget(ps4));
    assert_eq!(asks(&mut w), [radio::Ask::Forget(0x81)]);
    w.radio_note(radio::Note::Forgot);
    assert!(
        at(&w, b"PS4").is_none() && at(&w, b"A50").is_none(),
        "the paired rows dropped"
    );
    assert_eq!(
        asks(&mut w),
        [radio::Ask::Search],
        "looked for at once, to pair it afresh (R804)"
    );
    w.radio_note(note(0x80, b"A50", radio::Kind::Headset));
    assert!(at(&w, b"A50").is_some() && at(&w, b"PS4").is_none());
    draw(&mut w);
}

fn offer_note(name: &[u8]) -> radio::Note {
    let mut from = [0u8; 32];
    from[..7].copy_from_slice(b"Pixel 8");
    let mut n = [0u8; radio::FILE_NAME];
    n[..name.len()].copy_from_slice(name);
    radio::Note::FileOffered {
        from,
        from_len: 7,
        name: n,
        name_len: name.len() as u8,
        len: 3_250_585,
    }
}

#[test]
fn a_file_offered_is_asked_once_and_kept_only_on_keep_by_stylus_and_dpad() {
    for look in [OfferLook::Card, OfferLook::Sheet] {
        for dpad in [false, true] {
            let mut w = Wireless::new(Layout::Tabs, true, true);
            w.offer_look(look);
            // the shell says it each pass: one redraw, then nothing
            assert_eq!(w.radio(offer_note(b"a.jpg"), &ctx()), Reply::Redraw);
            assert_eq!(w.radio(offer_note(b"a.jpg"), &ctx()), Reply::Nothing);
            assert_eq!(w.tab, Radio::Bluetooth);
            assert_eq!(w.softkeys(), ("Back", ""));
            if dpad {
                let seen = walk_all(&mut w);
                assert!(seen.contains(&Hit::File(FileKey::Keep)), "{seen:?}");
                assert!(seen.contains(&Hit::File(FileKey::Decline)), "{seen:?}");
            }
            assert!(asks(&mut w).is_empty(), "nothing answered unasked");
            tap_hit(&mut w, Hit::File(FileKey::Keep));
            assert_eq!(asks(&mut w), [radio::Ask::FileAnswer(true)]);
            // said again in the same pass as the tap: not asked again
            assert_eq!(w.radio(offer_note(b"a.jpg"), &ctx()), Reply::Nothing);
            draw(&mut w);
            assert!(w.hits.find(Hit::File(FileKey::Keep)).is_none());
            w.radio_note(radio::Note::FileDone { kept: true });
            tap_hit(&mut w, Hit::File(FileKey::Done));
            assert!(w.offer.is_none());
            assert!(asks(&mut w).is_empty());
        }
    }
}

#[test]
fn a_file_declined_asks_no_and_closes() {
    let mut w = Wireless::new(Layout::OnePage, true, true);
    w.radio(offer_note(b"b.txt"), &ctx());
    tap_hit(&mut w, Hit::File(FileKey::Decline));
    assert_eq!(asks(&mut w), [radio::Ask::FileAnswer(false)]);
    assert!(w.offer.is_none());
    // the service's end (no answer in time, or the link lost) while asked
    w.radio(offer_note(b"c.txt"), &ctx());
    w.radio_note(radio::Note::FileDone { kept: false });
    draw(&mut w);
    assert!(w.hits.find(Hit::File(FileKey::Keep)).is_none());
    assert!(w.nav.find(Hit::File(FileKey::Done)).is_some());
    assert_eq!(w.softkeys(), ("Back", "Done"));
    // the right soft key closes it, nothing asked
    w.key(Key::SoftRight);
    assert!(w.offer.is_none());
    assert!(asks(&mut w).is_empty());
    // and Decline by the soft key while asked
    w.radio(offer_note(b"d.txt"), &ctx());
    w.key(Key::SoftLeft);
    assert_eq!(asks(&mut w), [radio::Ask::FileAnswer(false)]);
}

#[test]
fn a_keyboard_the_community_paired_says_known_to_work() {
    assert!(known(b"Arteck HB030B"));
    assert!(known(b"Kensington KEYFOLIO PRO"));
    assert!(!known(b"Freedom Pro"));
    assert!(!known(b"HB03"));
}

/// A Wireless page joined to "Home" at 192.168.1.138.
fn joined_home(layout: Layout) -> Wireless {
    let mut w = Wireless::new(layout, false, false);
    w.tap(Hit::Switch(Radio::WiFi));
    w.radio_note(net_note(b"Home", -50, radio::Lock::Wpa3, true));
    w.radio_note(radio::Note::ScanDone);
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Home");
    w.radio_note(radio::Note::WifiJoined {
        name,
        len: 4,
        addr: [192, 168, 1, 138],
    });
    asks(&mut w);
    w
}

#[test]
fn disconnect_and_check_are_one_tap_and_reached_by_both() {
    for layout in [Layout::OnePage, Layout::Tabs] {
        let mut w = joined_home(layout);
        let seen = walk(&mut w);
        assert!(
            seen.contains(&Hit::Link),
            "{layout:?}: DISCONNECT not reached"
        );
        assert!(seen.contains(&Hit::Check), "{layout:?}: CHECK not reached");
        // CHECK: one ask, not repeated while it runs
        tap_hit(&mut w, Hit::Check);
        assert_eq!(asks(&mut w), [radio::Ask::WifiCheck]);
        tap_hit(&mut w, Hit::Check);
        assert!(asks(&mut w).is_empty());
        w.radio_note(radio::Note::WifiChecked {
            router: radio::Hop::Ms(3),
            lookup: radio::Hop::Ms(24),
            internet: radio::Hop::Ms(19),
        });
        assert_eq!(
            w.check,
            Check::Done([radio::Hop::Ms(3), radio::Hop::Ms(24), radio::Hop::Ms(19)])
        );
        // DISCONNECT, then the same row's CONNECT joins it again
        tap_hit(&mut w, Hit::Link);
        assert_eq!(asks(&mut w), [radio::Ask::WifiLeave]);
        w.radio_note(radio::Note::WifiLeft);
        assert_eq!(w.check, Check::Idle);
        draw(&mut w);
        assert!(
            w.hits.find(Hit::Check).is_none(),
            "CHECK shown while not joined"
        );
        tap_hit(&mut w, Hit::Link);
        assert_eq!(asks(&mut w), [radio::Ask::WifiJoin]);
        assert!(w.scanning);
        let mut name = [0u8; 32];
        name[..4].copy_from_slice(b"Home");
        w.radio_note(radio::Note::WifiJoined {
            name,
            len: 4,
            addr: [192, 168, 1, 138],
        });
        assert!(w.left.is_none());
        tap_hit(&mut w, Hit::Link);
        assert_eq!(asks(&mut w), [radio::Ask::WifiLeave], "{layout:?}");
    }
}

#[test]
fn no_connection_card_without_a_network_or_with_wi_fi_off() {
    let mut w = Wireless::new(Layout::OnePage, false, false);
    w.tap(Hit::Switch(Radio::WiFi));
    draw(&mut w);
    assert!(w.nav.find(Hit::Link).is_none());
    let mut w = joined_home(Layout::OnePage);
    w.tap(Hit::Switch(Radio::WiFi));
    draw(&mut w);
    assert!(w.nav.find(Hit::Link).is_none());
    assert!(w.nav.find(Hit::Check).is_none());
}

#[test]
fn the_check_says_where_the_path_stopped() {
    use radio::Hop::{Ms, NoAnswer, Skipped};
    let say = |h| {
        let mut t = [0u8; 80];
        let n = check_words(h, &mut t);
        String::from_utf8(t[..n].to_vec()).unwrap()
    };
    assert_eq!(
        say([Ms(3), Ms(24), Ms(19)]),
        "Router 3 ms, name 24 ms, internet 19 ms"
    );
    assert_eq!(
        say([Ms(3), Ms(24), NoAnswer]),
        "Router 3 ms, name 24 ms, no answer from the internet"
    );
    assert_eq!(
        say([Ms(3), NoAnswer, Skipped]),
        "Router 3 ms, no answer from the name server"
    );
    assert_eq!(
        say([NoAnswer, Skipped, Skipped]),
        "No answer from the router"
    );
    assert_eq!(say([Skipped, Skipped, Skipped]), "Not connected");
    assert_eq!(
        say([Ms(65535), Ms(0), Ms(1000)]),
        "Router 65535 ms, name 0 ms, internet 1000 ms"
    );
}

/// A page with Wi-Fi on hearing "Home" (WPA3, not saved) and "Mine"
/// (saved, not joined).
fn hearing() -> Wireless {
    let mut w = Wireless::new(Layout::OnePage, false, false);
    w.tap(Hit::Switch(Radio::WiFi));
    w.radio_note(net_note(b"Home", -50, radio::Lock::Wpa3, false));
    w.radio_note(net_note(b"Mine", -60, radio::Lock::Wpa2, true));
    w.radio_note(radio::Note::ScanDone);
    asks(&mut w);
    w
}

fn net_i(w: &Wireless, name: &[u8]) -> u8 {
    w.nets
        .iter()
        .position(|n| n.is_some_and(|n| n.name() == name))
        .unwrap() as u8
}

fn type_in(w: &mut Wireless, s: &[u8]) {
    for &c in s {
        w.event(Event::Char(char::from(c)), &ctx());
    }
}

#[test]
fn join_types_a_password_shows_it_on_ask_and_never_logs_it() {
    let mut w = hearing();
    let home = net_i(&w, b"Home");
    tap_hit(&mut w, Hit::Net(home));
    tap_hit(&mut w, Hit::NetKey(home));
    assert_eq!(w.keyboard(), Some(rp_app::Field::Password));
    assert_eq!(w.softkeys(), ("Back", ""));
    // the D-pad and the stylus reach the field, SHOW and JOIN
    let seen = walk(&mut w);
    for h in [Hit::JoinField, Hit::JoinShow, Hit::JoinGo] {
        assert!(seen.contains(&h), "{h:?} not reached: {seen:?}");
    }
    // under 8 characters JOIN and DONE do nothing
    type_in(&mut w, b"short");
    tap_hit(&mut w, Hit::JoinGo);
    w.event(Event::Done, &ctx());
    assert!(asks(&mut w).is_empty());
    assert!(w.joining.is_some());
    type_in(&mut w, b"er pass");
    w.event(Event::Delete, &ctx());
    type_in(&mut w, b"s!");
    // dots until SHOW
    assert!(!w.joining.unwrap().show);
    tap_hit(&mut w, Hit::JoinShow);
    assert!(w.joining.unwrap().show);
    w.event(Event::Done, &ctx());
    let a = asks(&mut w);
    let [
        radio::Ask::WifiSave {
            name,
            len: 4,
            pass,
            plen,
            hidden: false,
        },
    ] = a[..]
    else {
        panic!("{a:?}")
    };
    assert_eq!(&name[..4], b"Home");
    assert_eq!(&pass[..usize::from(plen)], b"shorter pass!");
    // the OS's log line for an ask ("asked {a:?}") never holds it
    let logged = format!("{:?}", a[0]);
    assert!(
        !logged.contains("115") && !logged.contains("short"),
        "{logged}"
    );
    assert!(logged.contains("-character password"), "{logged}");
    // the page closed, its copy wiped; the connection card says joining
    assert!(w.joining.is_none());
    assert_eq!(w.trying.map(|t| t.len), Some(4));
    assert_eq!(w.keyboard(), None);
    draw(&mut w);
    assert!(w.nav.find(Hit::Link).is_some(), "CANCEL while joining");
}

#[test]
fn a_wrong_password_is_said_and_try_again_asks_it_once_more() {
    let mut w = hearing();
    let home = net_i(&w, b"Home");
    tap_hit(&mut w, Hit::Net(home));
    tap_hit(&mut w, Hit::NetKey(home));
    type_in(&mut w, b"not the one");
    tap_hit(&mut w, Hit::JoinGo);
    assert_eq!(asks(&mut w).len(), 1);
    w.radio_note(radio::Note::WifiLeft);
    w.radio_note(radio::Note::WifiRefused(radio::WifiWhy::WrongPassword));
    assert_eq!(w.refused, Some(radio::WifiWhy::WrongPassword));
    // TRY AGAIN: the password page again, empty
    tap_hit(&mut w, Hit::Link);
    let j = w.joining.expect("the page again");
    assert_eq!(j.plen, 0);
    assert_eq!(j.net.name(), b"Home");
    // Cancel closes it, nothing asked
    w.event(Event::Key(Key::SoftLeft), &ctx());
    assert!(w.joining.is_none());
    assert!(asks(&mut w).is_empty());
}

#[test]
fn cancel_while_joining_forgets_it() {
    let mut w = hearing();
    let home = net_i(&w, b"Home");
    tap_hit(&mut w, Hit::Net(home));
    tap_hit(&mut w, Hit::NetKey(home));
    type_in(&mut w, b"12345678");
    tap_hit(&mut w, Hit::JoinGo);
    asks(&mut w);
    tap_hit(&mut w, Hit::Link);
    let a = asks(&mut w);
    assert!(
        matches!(a[..], [radio::Ask::WifiForget { len: 4, .. }]),
        "{a:?}"
    );
    assert!(w.trying.is_none());
}

#[test]
fn forget_on_a_saved_network_asks_the_os_and_drops_its_mark() {
    let mut w = hearing();
    let mine = net_i(&w, b"Mine");
    tap_hit(&mut w, Hit::Net(mine));
    tap_hit(&mut w, Hit::NetKey(mine));
    let a = asks(&mut w);
    let [radio::Ask::WifiForget { name, len: 4 }] = a[..] else {
        panic!("{a:?}")
    };
    assert_eq!(&name[..4], b"Mine");
    assert!(!w.nets[usize::from(mine)].unwrap().saved);
}

#[test]
fn scan_rescans_networks_and_find_searches_devices() {
    let mut w = hearing();
    assert_eq!(w.softkeys().1, "Scan");
    w.event(Event::Key(Key::SoftRight), &ctx());
    assert_eq!(asks(&mut w), [radio::Ask::WifiScan]);
    assert!(w.scanning);
    // Wi-Fi off: Scan switches it on
    let mut w = Wireless::new(Layout::Tabs, false, false);
    assert_eq!(w.softkeys().1, "Scan");
    w.event(Event::Key(Key::SoftRight), &ctx());
    assert_eq!(asks(&mut w), [radio::Ask::WifiPower(true)]);
    // layout B's Bluetooth page: Find
    w.tap(Hit::Chip(Radio::Bluetooth));
    asks(&mut w);
    assert_eq!(w.softkeys().1, "Scan");
    w.event(Event::Key(Key::SoftRight), &ctx());
    assert!(asks(&mut w).contains(&radio::Ask::Search));
}

#[test]
fn taking_an_ask_empties_its_slot_and_keeps_the_order() {
    let mut q = [None; 4];
    let mut p = radio::Hidden([0u8; radio::PASS]);
    p.0[..8].copy_from_slice(b"secret!!");
    q[0] = Some(radio::Ask::WifiSave {
        name: [b'n'; 32],
        len: 1,
        pass: p,
        plen: 8,
        hidden: false,
    });
    q[1] = Some(radio::Ask::WifiScan);
    let a = radio::take_ask(&mut q);
    assert!(matches!(a, Some(radio::Ask::WifiSave { plen: 8, .. })));
    assert_eq!(q[0], Some(radio::Ask::WifiScan));
    // the slot it left is empty and last (its bytes overwritten by a
    // zeroed save before it was emptied: unsafe code would be needed to
    // read them back, and the crate forbids it)
    assert_eq!(q[3], None);
    assert_eq!(radio::take_ask(&mut q), Some(radio::Ask::WifiScan));
    assert_eq!(radio::take_ask(&mut q), None);
    assert_eq!(radio::take_ask(&mut []), None);
}

#[test]
fn details_open_ask_the_os_show_every_row_and_renew_asks_once() {
    for layout in [Layout::OnePage, Layout::Tabs] {
        let mut w = joined_home(layout);
        tap_hit(&mut w, Hit::Details);
        assert_eq!(asks(&mut w), [radio::Ask::WifiInfo]);
        w.radio_note(radio::Note::WifiInfo(radio::WifiInfo {
            mac: [0, 0x0F, 0x20, 0xAA, 0xBB, 0xCC],
            mask: [255, 255, 255, 0],
            router: [192, 168, 1, 1],
            dns: [[192, 168, 1, 1], [1, 1, 1, 1]],
            channel: 11,
            dbm: -50,
            rate: 22,
            lease: 86_400,
            left: 86_000,
            sent: 1234,
            got: 4_000_000,
            ..Default::default()
        }));
        let seen = walk(&mut w);
        assert!(seen.contains(&Hit::Renew), "{layout:?}: RENEW not reached");
        tap_hit(&mut w, Hit::Renew);
        assert_eq!(asks(&mut w), [radio::Ask::WifiRenew]);
        // HIDE closes them; leaving clears them
        tap_hit(&mut w, Hit::Details);
        assert!(!w.details);
        tap_hit(&mut w, Hit::Details);
        asks(&mut w);
        w.radio_note(radio::Note::WifiLeft);
        assert!(!w.details && w.info.is_none());
    }
}

#[test]
fn the_details_words() {
    let s = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
    let mut t = [0u8; 16];
    assert_eq!(s(dec32(0, &mut t)), "0");
    assert_eq!(s(dec32(999, &mut t)), "999");
    assert_eq!(s(dec32(1000, &mut t)), "1,000");
    assert_eq!(s(dec32(4_000_000, &mut t)), "4,000,000");
    assert_eq!(s(dec32(u32::MAX, &mut t)), "4,294,967,295");
    let mut o = [0u8; 32];
    let n = span(86_400, &mut o);
    assert_eq!(s(&o[..n]), "24 h");
    let n = span(86_000, &mut o);
    assert_eq!(s(&o[..n]), "23 h 53 min");
    let n = span(0, &mut o);
    assert_eq!(s(&o[..n]), "1 min");
    let mut v = [0u8; 64];
    let n = mac_in([0, 0x0F, 0x20, 0xAA, 0xBB, 0xCC], &mut v);
    assert_eq!(s(&v[..n]), "00:0F:20:AA:BB:CC");
    let n = ip_or_none([0; 4], &mut v);
    assert_eq!(s(&v[..n]), "None");
    // the bars' edges, both sides
    assert_eq!(signal_word(-55), b"excellent");
    assert_eq!(signal_word(-56), b"good");
    assert_eq!(signal_word(-67), b"good");
    assert_eq!(signal_word(-68), b"fair");
    assert_eq!(signal_word(-85), b"weak");
    assert_eq!(signal_word(-86), b"very weak");
    assert_eq!(signal_word(-128), b"very weak");
    for d in [-128i8, -1, 0] {
        assert_eq!(bars_of(i16::from(d)) > 0, d >= -85, "{d}");
    }
}

#[test]
fn ping_starts_at_the_router_reads_the_address_and_shows_each_echo() {
    let mut w = joined_home(Layout::OnePage);
    tap_hit(&mut w, Hit::Details);
    w.radio_note(radio::Note::WifiInfo(radio::WifiInfo {
        router: [192, 168, 1, 1],
        ..Default::default()
    }));
    asks(&mut w);
    tap_hit(&mut w, Hit::PingOpen);
    let p = w.pinging.unwrap();
    assert_eq!(&p.addr[..usize::from(p.alen)], b"192.168.1.1");
    assert_eq!(w.keyboard(), Some(rp_app::Field::Number));
    assert_eq!(w.softkeys(), ("Back", ""));
    let seen = walk(&mut w);
    assert!(
        seen.contains(&Hit::PingGo) && seen.contains(&Hit::PingField),
        "{seen:?}"
    );
    // a bad address is said, not sent
    for _ in 0..11 {
        w.event(Event::Delete, &ctx());
    }
    type_in(&mut w, b"10.0.0");
    w.event(Event::Done, &ctx());
    assert!(asks(&mut w).is_empty());
    assert!(w.pinging.unwrap().bad);
    // letters aren't typed
    type_in(&mut w, b"x.5");
    tap_hit(&mut w, Hit::PingGo);
    assert_eq!(asks(&mut w), [radio::Ask::WifiPing([10, 0, 0, 5])]);
    // asked once while it runs
    tap_hit(&mut w, Hit::PingGo);
    assert!(asks(&mut w).is_empty());
    use radio::Echo::*;
    w.radio_note(radio::Note::WifiPinged {
        replies: [Ms(3), NoAnswer, Waiting, Waiting],
        done: false,
    });
    draw(&mut w);
    w.radio_note(radio::Note::WifiPinged {
        replies: [Ms(3), NoAnswer, Ms(4), Ms(2)],
        done: true,
    });
    assert!(w.pinging.unwrap().done);
    tap_hit(&mut w, Hit::PingGo);
    assert_eq!(asks(&mut w).len(), 1, "PING again once done");
    w.event(Event::Key(Key::SoftLeft), &ctx());
    assert!(w.pinging.is_none());
}

#[test]
fn an_address_is_four_numbers_up_to_255() {
    assert_eq!(parse_ip(b"192.168.1.1"), Some([192, 168, 1, 1]));
    assert_eq!(parse_ip(b"0.0.0.0"), Some([0; 4]));
    assert_eq!(parse_ip(b"255.255.255.255"), Some([255; 4]));
    for bad in [
        &b"256.1.1.1"[..],
        b"1.1.1",
        b"1.1.1.1.1",
        b"1..1.1",
        b"",
        b"1.1.1.1.",
        b"0001.1.1.1",
        b"a.b.c.d",
    ] {
        assert_eq!(parse_ip(bad), None, "{:?}", core::str::from_utf8(bad));
    }
}

#[test]
fn a_network_added_by_hand_types_its_name_then_its_password_and_may_be_hidden() {
    let mut w = Wireless::new(Layout::OnePage, true, false);
    draw(&mut w);
    let seen = walk(&mut w);
    assert!(
        seen.contains(&Hit::AddNet),
        "ADD reached by the D-pad: {seen:?}"
    );
    tap_hit(&mut w, Hit::AddNet);
    assert_eq!(
        w.keyboard(),
        Some(rp_app::Field::Line),
        "the name first, no capitals"
    );
    // nothing typed: JOIN can't go
    tap_hit(&mut w, Hit::JoinGo);
    assert!(asks(&mut w).is_empty());
    type_in(&mut w, b"Attic");
    w.event(Event::Done, &ctx());
    assert_eq!(
        w.keyboard(),
        Some(rp_app::Field::Password),
        "DONE on the name: on to the password"
    );
    tap_hit(&mut w, Hit::AddHidden);
    let seen = walk(&mut w);
    for h in [Hit::AddName, Hit::AddHidden, Hit::JoinField, Hit::JoinGo] {
        assert!(seen.contains(&h), "{h:?} reached: {seen:?}");
    }
    // a short password can't go; an open one (none) can
    type_in(&mut w, b"short");
    tap_hit(&mut w, Hit::JoinGo);
    assert!(asks(&mut w).is_empty());
    type_in(&mut w, b"er pass");
    tap_hit(&mut w, Hit::JoinGo);
    let a = asks(&mut w);
    let [
        radio::Ask::WifiSave {
            name,
            len: 5,
            plen: 12,
            hidden: true,
            ..
        },
    ] = a[..]
    else {
        panic!("{a:?}")
    };
    assert_eq!(&name[..5], b"Attic");
    assert!(w.joining.is_none());
    // back to the name to fix it, then open (no password)
    tap_hit(&mut w, Hit::AddNet);
    type_in(&mut w, b"Cafe");
    tap_hit(&mut w, Hit::JoinField);
    assert_eq!(w.keyboard(), Some(rp_app::Field::Password));
    tap_hit(&mut w, Hit::AddName);
    w.event(Event::Delete, &ctx());
    assert_eq!(w.joining.unwrap().net.name(), b"Caf");
    tap_hit(&mut w, Hit::JoinGo);
    let a = asks(&mut w);
    assert!(
        matches!(
            a[..],
            [radio::Ask::WifiSave {
                len: 3,
                plen: 0,
                hidden: false,
                ..
            }]
        ),
        "{a:?}"
    );
}

#[test]
fn ip_settings_open_from_a_network_fill_from_the_os_check_and_save() {
    let mut w = joined_home(Layout::OnePage);
    asks(&mut w);
    // the joined network's row, open: IP SETTINGS under it, by D-pad too
    let home = (0..NETS as u8)
        .find(|&i| w.nets[usize::from(i)].is_some_and(|n| n.joined))
        .unwrap();
    w.open = Some(home);
    let seen = walk(&mut w);
    assert!(seen.contains(&Hit::AddrOpen(home)), "{seen:?}");
    tap_hit(&mut w, Hit::AddrOpen(home));
    let Some(radio::Ask::WifiAddressOf { name, len }) = asks(&mut w).first().copied() else {
        panic!("the settings asked of the OS")
    };
    assert_eq!(&name[..usize::from(len)], b"Home");
    assert_eq!(w.softkeys(), ("Back", ""));
    // by DHCP with a name server by hand: only the name servers typed
    w.radio_note(radio::Note::WifiAddress(radio::WifiAddress {
        dns: [[9, 9, 9, 9], [0; 4]],
        ..Default::default()
    }));
    let a = w.addressing.unwrap();
    assert!(!a.by_hand);
    assert_eq!(a.field(3), b"9.9.9.9");
    assert_eq!(a.at, 3);
    let seen = walk(&mut w);
    assert!(seen.contains(&Hit::AddrMode) && seen.contains(&Hit::AddrSave));
    assert!(
        !seen.contains(&Hit::AddrField(0)),
        "the address is the router's"
    );
    assert!(seen.contains(&Hit::AddrField(4)));
    // set by hand: a bad mask and an off-subnet gateway are said, not sent
    tap_hit(&mut w, Hit::AddrMode);
    assert_eq!(w.addressing.unwrap().at, 0);
    assert_eq!(w.keyboard(), Some(rp_app::Field::Number));
    type_in(&mut w, b"192.168.1.50");
    w.event(Event::Done, &ctx());
    type_in(&mut w, b"255.0.255.0");
    w.event(Event::Done, &ctx());
    type_in(&mut w, b"192.168.2.1");
    tap_hit(&mut w, Hit::AddrSave);
    assert!(asks(&mut w).is_empty());
    assert_eq!(w.addressing.unwrap().bad, 2, "the mask");
    assert_eq!(w.addressing.unwrap().at, 1, "the first bad field next");
    for _ in 0..15 {
        w.event(Event::Delete, &ctx());
    }
    type_in(&mut w, b"255.255.255.0");
    tap_hit(&mut w, Hit::AddrSave);
    assert!(asks(&mut w).is_empty());
    assert_eq!(w.addressing.unwrap().bad, BAD_SUBNET | 4, "the gateway");
    draw(&mut w);
    tap_hit(&mut w, Hit::AddrField(2));
    for _ in 0..15 {
        w.event(Event::Delete, &ctx());
    }
    type_in(&mut w, b"192.168.1.1");
    // DONE through the rest saves after the last field (the proxy's two
    // left blank: none)
    for _ in 0..5 {
        w.event(Event::Done, &ctx());
    }
    assert_eq!(
        asks(&mut w),
        [radio::Ask::WifiAddress {
            name,
            len,
            set: radio::WifiAddress {
                by_hand: true,
                addr: [192, 168, 1, 50],
                mask: [255, 255, 255, 0],
                router: [192, 168, 1, 1],
                dns: [[9, 9, 9, 9], [0; 4]],
                proxy: radio::WifiProxy::default(),
            },
        }]
    );
    assert!(w.addressing.unwrap().saved);
    // a web proxy (Connections): its host on the letters' keyboard, the
    // port on the numbers'; one without a port is said, not sent
    tap_hit(&mut w, Hit::AddrField(PROXY_FIELD as u8));
    assert_eq!(w.keyboard(), Some(rp_app::Field::Line));
    type_in(&mut w, b"Proxy.Example.org");
    tap_hit(&mut w, Hit::AddrSave);
    assert!(asks(&mut w).is_empty());
    assert_eq!(w.addressing.unwrap().bad, 1 << PORT_FIELD, "no port");
    assert_eq!(w.addressing.unwrap().at, PORT_FIELD as u8);
    assert_eq!(w.keyboard(), Some(rp_app::Field::Number));
    type_in(&mut w, b"3128x");
    w.event(Event::Done, &ctx());
    let Some(radio::Ask::WifiAddress { set, .. }) = asks(&mut w).first().copied() else {
        panic!("the proxy saved")
    };
    assert_eq!(
        (set.proxy.host(), set.proxy.port),
        (&b"proxy.example.org"[..], 3128),
        "lower case, the port's digits alone"
    );
    // the page read back with it
    w.radio_note(radio::Note::WifiAddress(set));
    let a = w.addressing.unwrap();
    assert_eq!(
        (a.field(PROXY_FIELD), a.field(PORT_FIELD)),
        (&b"proxy.example.org"[..], &b"3128"[..])
    );
    draw(&mut w);
    w.event(Event::Key(Key::SoftLeft), &ctx());
    assert!(w.addressing.is_none());
}

#[test]
fn an_address_set_by_hand_needs_an_address_and_mask_and_not_the_subnets_ends() {
    let mut a = Addressing {
        name: [0; 32],
        len: 0,
        by_hand: true,
        text: [[0; 15]; 5],
        lens: [0; 5],
        proxy: [0; radio::PROXY_HOST],
        plen: 0,
        port: [0; 5],
        port_len: 0,
        at: 0,
        bad: 0,
        saved: false,
    };
    let set = |a: &mut Addressing, k: usize, t: &[u8]| {
        a.text[k][..t.len()].copy_from_slice(t);
        a.lens[k] = t.len() as u8;
    };
    assert_eq!(a.read(), Err(3), "blank address and mask");
    set(&mut a, 0, b"10.0.0.0");
    set(&mut a, 1, b"255.0.0.0");
    assert_eq!(a.read(), Err(1), "the subnet's own address");
    set(&mut a, 0, b"10.255.255.255");
    assert_eq!(a.read(), Err(1), "its broadcast");
    set(&mut a, 0, b"10.1.2.3");
    let ok = a.read().unwrap();
    assert_eq!(
        (ok.addr, ok.router, ok.dns),
        ([10, 1, 2, 3], [0; 4], [[0; 4]; 2]),
        "no gateway: fine"
    );
    set(&mut a, 2, b"10.1.2.3");
    assert_eq!(a.read(), Err(BAD_SUBNET | 4), "the gateway is not us");
    set(&mut a, 3, b"1.1.1");
    set(&mut a, 2, b"10.9.9.9");
    assert_eq!(a.read(), Err(8), "a bad name server");
    // automatic: the address fields aren't read at all
    a.by_hand = false;
    set(&mut a, 0, b"junk");
    set(&mut a, 3, b"1.1.1.1");
    assert_eq!(
        a.read(),
        Ok(radio::WifiAddress {
            dns: [[1, 1, 1, 1], [0; 4]],
            ..Default::default()
        })
    );
    // a proxy: a host whose ends are a dot or dash is said; a port of 0
    // or past 65535 is said; blank is none, whatever its port says
    let proxy = |a: &mut Addressing, h: &[u8], p: &[u8]| {
        a.proxy[..h.len()].copy_from_slice(h);
        a.plen = h.len() as u8;
        a.port[..p.len()].copy_from_slice(p);
        a.port_len = p.len() as u8;
        a.read()
    };
    assert_eq!(proxy(&mut a, b"-x.org", b"80"), Err(1 << PROXY_FIELD));
    assert_eq!(proxy(&mut a, b"x.org", b"0"), Err(1 << PORT_FIELD));
    assert_eq!(proxy(&mut a, b"x.org", b"65536"), Err(1 << PORT_FIELD));
    assert_eq!(
        proxy(&mut a, b"", b"80").map(|s| s.proxy),
        Ok(radio::WifiProxy::default())
    );
    let ok = proxy(&mut a, b"10.0.0.1", b"8080").unwrap().proxy;
    assert_eq!((ok.host(), ok.port), (&b"10.0.0.1"[..], 8080));
}

/// The owner, kit os-0019: "wifi/bt button show no popupscreen of what its
/// doing when pressed". A switch pressed says what the radio is doing until
/// the radio service says it's done, and an old word doesn't flip it back.
#[test]
fn a_switch_pressed_says_the_radio_is_turning_on_until_it_is() {
    let says = |w: &mut Wireless, words: &[u8]| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *w, &mut f, &ctx());
        f.cmds()
            .any(|c| matches!(*c, Cmd::Text { text, .. } if f.text_of(text) == words))
    };
    let mut w = Wireless::sample(Layout::OnePage);
    w.radios(false, false);
    tap_hit(&mut w, Hit::Switch(Radio::WiFi));
    assert!(says(&mut w, b"Turning on: starting the radio"));
    w.radios(false, false);
    assert!(w.wifi, "the old word doesn't flip the switch back");
    assert!(says(&mut w, b"Turning on: starting the radio"));
    w.radios(true, false);
    assert!(!says(&mut w, b"Turning on: starting the radio"));
    assert!(says(&mut w, b"ON"));
    tap_hit(&mut w, Hit::Switch(Radio::Bluetooth));
    assert!(w.bt_going == Some(true));
    w.radios(true, true);
    assert!(w.bt_going.is_none());
}

/// The owner, kit os-0019: "bt find devices ... i push on it and have no
/// idea if its working or not". Find says it's looking, can be stopped,
/// and says what it found.
#[test]
fn find_says_it_is_looking_and_then_what_it_found() {
    let says = |w: &mut Wireless, words: &[u8]| {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *w, &mut f, &ctx());
        f.cmds()
            .any(|c| matches!(*c, Cmd::Text { text, .. } if f.text_of(text).starts_with(words)))
    };
    let mut w = Wireless::sample(Layout::OnePage);
    w.bt = true;
    w.searching = false;
    tap_hit(&mut w, Hit::Pair);
    assert!(w.searching);
    assert!(says(&mut w, b"Looking for devices"));
    assert!(says(&mut w, b"STOP"));
    w.radio_note(radio::Note::SearchDone);
    assert!(!w.searching);
    assert!(!says(&mut w, b"Looking for devices"));
    assert!(
        says(&mut w, b"Nothing found")
            || says(&mut w, b"1 device found")
            || w.found_last.is_some_and(|n| n > 1)
    );
    tap_hit(&mut w, Hit::Pair);
    tap_hit(&mut w, Hit::Pair);
    assert!(!w.searching, "tapped again while looking: stopped");
}

/// The owner, 2026-12-11: "i said the bluetooth symbol and the signal
/// strenght percentage". The hero shows the link's signal the radio
/// service reads, no battery, and drops it once nothing is connected.
#[test]
fn the_bluetooth_hero_shows_the_links_signal_percent_and_drops_it_when_gone() {
    // the hero under the lists on Bluetooth's page (R757): read scrolled
    let says = shows;
    let mut w = Wireless::sample(Layout::Tabs);
    w.show_tab(Radio::Bluetooth);
    w.radios(true, true);
    // the X51v's radio holds one link: the sample's keyboard let go
    w.found(Dev::new(
        b"Folding keyboard",
        Kind::Keyboard,
        true,
        false,
        None,
    ));
    let cx = ctx();
    let headset = |connected| {
        let mut n = [0u8; 32];
        n[..3].copy_from_slice(b"A50");
        radio::Note::Found {
            id: 0x80,
            name: n,
            len: 3,
            kind: radio::Kind::Headset,
            paired: true,
            connected,
        }
    };
    let _ = w.radio(headset(true), &cx);
    assert!(!says(&mut w, b"72%"), "no number before the first read");
    let _ = w.radio(radio::Note::BtSignal { percent: 72 }, &cx);
    assert!(says(&mut w, b"72%"));
    let _ = w.radio(radio::Note::BtSignal { percent: 140 }, &cx);
    assert!(says(&mut w, b"100%"), "held to 100");
    let _ = w.radio(headset(false), &cx);
    assert!(!says(&mut w, b"100%"), "gone: no signal shown");
    let _ = w.radio(headset(true), &cx);
    assert!(!says(&mut w, b"100%"), "a new link waits for its own read");
}

#[test]
fn no_bluetooth_words_run_under_a_key_or_past_their_card_at_any_scroll() {
    // R726 (the owner's photo, kit os-0020): "2 devices found: tap one
    // above to pa.." ran under its FIND key, and a device that sent no name
    // was titled "No use here yet". Every state of the Bluetooth page, at
    // every scroll, both checks every app screen is held to.
    let found = |w: &mut Wireless, id: u8, name: &[u8]| {
        let mut n = [0u8; 32];
        n[..name.len()].copy_from_slice(name);
        w.radio_note(radio::Note::Found {
            id,
            name: n,
            len: name.len() as u8,
            kind: radio::Kind::Other,
            paired: false,
            connected: false,
        });
    };
    for state in 0..4 {
        let mut w = Wireless::sample(Layout::Tabs);
        w.show_tab(Radio::Bluetooth);
        match state {
            // looking
            1 => {
                tap_hit(&mut w, Hit::Pair);
            }
            // two found, one with no name
            2 => {
                tap_hit(&mut w, Hit::Pair);
                found(&mut w, 40, b"");
                found(&mut w, 41, b"DAL-9067");
                w.radio_note(radio::Note::SearchDone);
            }
            // nothing found
            3 => {
                tap_hit(&mut w, Hit::Pair);
                w.radio_note(radio::Note::SearchDone);
            }
            _ => {}
        }
        for scroll in (0..700).step_by(10) {
            w.list.scroll.set(scroll);
            let mut f = Box::new(Frame::new());
            rp_app::guard::draw_through(&mut w, &mut f, &ctx());
            if let Some((ink, key, t)) = kit::covered_text(&f) {
                panic!(
                    "state {state}, scroll {scroll}: {:?} at {ink:?} under a key at {key:?}",
                    String::from_utf8_lossy(t)
                );
            }
            if let Some((ink, within, t)) = kit::clipped_text(&f) {
                panic!(
                    "state {state}, scroll {scroll}: {:?} at {ink:?} past {within:?}",
                    String::from_utf8_lossy(t)
                );
            }
        }
        // a nameless device is titled as one, not by the words for its
        // use (the photo: "No use here yet" over a bare "Found")
        if state == 2 {
            let mut seen = Vec::new();
            for scroll in (0..700).step_by(40) {
                w.list.scroll.set(scroll);
                let mut f = Box::new(Frame::new());
                rp_app::guard::draw_through(&mut w, &mut f, &ctx());
                for c in f.cmds() {
                    if let Cmd::Text { text, .. } = *c {
                        seen.push(f.text_of(text).to_vec());
                    }
                }
            }
            assert!(
                seen.iter().any(|t| t == b"Unnamed device"),
                "titled as nameless"
            );
            assert!(!seen.iter().any(|t| t == b"Found"), "no bare Found");
        }
    }
}

/// R725 (the owner, kit os-0020: "the bt connection process is still VERY
/// clumsy and NOT intuitive"): the page looks as it opens; one tap on a
/// found headset pairs it with no notice to tap past, the pairing page
/// closes and the same row connects it as soon as its bond is numbered;
/// a second tap while it connects asks nothing more; connected, it says so.
#[test]
fn one_tap_on_a_found_headset_pairs_and_connects_it_in_its_row() {
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    assert_eq!(asks(&mut w), [radio::Ask::Search], "looking as it opens");
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    let note = |id, paired, connected| radio::Note::Found {
        id,
        name,
        len: 3,
        kind: radio::Kind::Headset,
        paired,
        connected,
    };
    w.radio_note(note(4, false, false));
    let i = (0..DEVS as u8)
        .find(|&i| w.dev(i).is_some_and(|d| d.name() == b"A50"))
        .unwrap();
    tap_hit(&mut w, Hit::Dev(i));
    let a = asks(&mut w);
    assert_eq!(
        a[0],
        radio::Ask::Stop,
        "the search ended for the pairing: {:?}",
        a.len()
    );
    assert!(
        matches!(a[1], radio::Ask::Pair { id: 4, len: 4, .. }),
        "paired at once with the first fixed PIN"
    );
    assert_eq!(a.len(), 2);
    // paired: the pairing page closes, the row says it connects
    w.radio_note(radio::Note::Paired);
    assert!(w.pairing().is_none(), "the pairing page closed");
    assert!(
        asks(&mut w).is_empty(),
        "no connection before its bond's number"
    );
    // its bond's number (the OS tells the bonds at once): connected
    w.radio_note(note(0x80, true, false));
    assert_eq!(asks(&mut w), [radio::Ask::Connect(0x80)]);
    draw(&mut w);
    assert_eq!(w.dev(i).unwrap().id, 0x80);
    // a second tap on CONNECT while it connects: nothing more asked
    w.dev_open = Some(i);
    tap_hit(&mut w, Hit::DevLink(i));
    assert!(asks(&mut w).is_empty(), "one connection at a time");
    // the stream open: connected
    w.radio_note(note(0x80, true, true));
    assert!(w.dev(i).unwrap().connected);
    assert!(asks(&mut w).is_empty());
}

/// R757 (the owner, kit os-0025: "the screen should have a user selectable
/// button, i am very confused with what i am supposed to do here and have
/// no buttons that make me feel like i have any control over it"): a
/// found headset is one tap from playing, every step of it on its own row
/// with a key the stylus and the D-pad reach, the list never covered.
#[test]
fn a_found_headset_pairs_on_its_row_with_cancel_and_lands_in_my_devices() {
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    let _ = asks(&mut w);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    w.radio_note(radio::Note::Found {
        id: 0,
        name,
        len: 3,
        kind: radio::Kind::Headset,
        paired: false,
        connected: false,
    });
    let i = (0..DEVS as u8).find(|&i| w.dev(i).is_some()).unwrap();
    assert!(
        shows(&mut w, b"FOUND NEARBY: LOOKING..."),
        "the page looks by itself"
    );
    assert!(shows(&mut w, b"Audio: tap PAIR to use it"));
    tap_hit(&mut w, Hit::Dev(i));
    // its PINs tried behind its row, CANCEL on it, by both
    assert!(shows(&mut w, b"Pairing: trying its PIN, 1 of 4"));
    assert!(walk(&mut w).contains(&Hit::PairKey(PairKey::Cancel)));
    assert!(w.nav.find(Hit::Pair).is_some(), "the list stays under it");
    w.pair_result(PairResult::Paired);
    assert!(w.pairing().is_none());
    assert!(shows(&mut w, b"MY DEVICES"));
    assert!(shows(&mut w, b"Audio: Connecting..."));
    // no page left to dismiss: the right soft key is Done again
    assert_eq!(w.softkeys(), ("Back", "Scan"));
}

/// R757: kit os-0026 found the A50, but its row lay under the screen's foot
/// below the hero, and no pairing was asked. The Bluetooth page opens on the
/// switch and the lists: a found headset's PAIR is on the first screen.
#[test]
fn a_found_device_s_pair_is_on_the_first_screen() {
    let mut w = Wireless::sample(Layout::Tabs);
    w.show_tab(Radio::Bluetooth);
    let mut name = [0u8; 32];
    name[..3].copy_from_slice(b"A50");
    w.radio_note(radio::Note::Found {
        id: 2,
        name,
        len: 3,
        kind: radio::Kind::Headset,
        paired: false,
        connected: false,
    });
    let i = (0..DEVS as u8)
        .find(|&i| w.dev(i).is_some_and(|d| d.name() == b"A50"))
        .unwrap();
    draw(&mut w);
    assert!(
        w.hits.find(Hit::Dev(i)).is_some(),
        "on screen without a scroll"
    );
}

/// os-0038 (the owner's A50 and a Pixoo-Max, both "Audio", both unnamed):
/// a pairing's row kept the search's number, so FORGET asked "forget 1"
/// (no such bond) three times, and the bond's note, unnamed, came as a
/// second row ("2 things pair at the same time"). The row takes the
/// bond's number: one row, forgotten by its bond, in either order of the
/// OS's notes.
#[test]
fn a_paired_device_s_row_takes_its_bond_s_number_and_is_forgotten_by_it() {
    for found_first in [false, true] {
        let mut w = Wireless::new(Layout::Tabs, false, true);
        w.show_tab(Radio::Bluetooth);
        w.radio_note(found(0, b"", radio::Kind::Headset));
        w.radio_note(found(1, b"", radio::Kind::Headset));
        let _ = asks(&mut w);
        let row = (0..DEVS as u8)
            .find(|&i| w.dev(i).is_some_and(|d| d.id == 1))
            .unwrap();
        tap_hit(&mut w, Hit::Dev(row));
        let bond = radio::Note::Found {
            id: 0x80,
            name: [0; 32],
            len: 0,
            kind: radio::Kind::Headset,
            paired: true,
            connected: true,
        };
        if found_first {
            w.radio_note(bond);
            w.pair_result(PairResult::Paired);
        } else {
            w.pair_result(PairResult::Paired);
            w.radio_note(bond);
        }
        let paired: Vec<_> = (0..DEVS as u8)
            .filter_map(|i| w.dev(i))
            .filter(|d| d.paired)
            .collect();
        assert_eq!(
            paired.len(),
            1,
            "one paired row (found first: {found_first})"
        );
        assert_eq!(
            paired[0].id, 0x80,
            "the bond's number (found first: {found_first})"
        );
        // the other "Audio" device is still only found
        assert!(
            (0..DEVS as u8)
                .filter_map(|i| w.dev(i))
                .any(|d| !d.paired && d.id == 0)
        );
        // FORGET (asked twice) asks for the bond
        let _ = asks(&mut w);
        let at = (0..DEVS as u8)
            .find(|&i| w.dev(i).is_some_and(|d| d.paired))
            .unwrap();
        // its row opened (FORGET is on it)
        tap_hit(&mut w, Hit::Dev(at));
        let _ = asks(&mut w);
        tap_hit(&mut w, Hit::DevForget(at));
        tap_hit(&mut w, Hit::DevForget(at));
        assert!(
            asks(&mut w).contains(&radio::Ask::Forget(0x80)),
            "forgotten by its bond (found first: {found_first})"
        );
    }
}

/// os-0038: a search finds devices first and reads their names after; the
/// owner saw "Unnamed device" on every row while the OS's notes named the
/// A50 and the rest. A row takes its device's name when it comes.
#[test]
fn a_found_device_s_row_takes_its_name_when_it_comes() {
    let mut w = Wireless::new(Layout::Tabs, false, true);
    w.show_tab(Radio::Bluetooth);
    w.radio_note(found(1, b"", radio::Kind::Headset));
    w.radio_note(found(0, b"", radio::Kind::Headset));
    w.radio_note(found(1, b"A50", radio::Kind::Headset));
    w.radio_note(found(0, b"Pixoo-Max", radio::Kind::Headset));
    let names: Vec<Vec<u8>> = (0..DEVS as u8)
        .filter_map(|i| w.dev(i))
        .map(|d| d.name().to_vec())
        .collect();
    assert_eq!(names.len(), 2, "one row each: {names:?}");
    assert!(names.contains(&b"A50".to_vec()), "{names:?}");
    assert!(names.contains(&b"Pixoo-Max".to_vec()), "{names:?}");
    assert!(shows(&mut w, b"A50"));
}

#[test]
fn power_save_is_asked_on_opening_and_stepped_by_stylus_and_dpad() {
    use radio::{Ask, Doze, Note};
    let mut w = Wireless::new(Layout::Tabs, true, true);
    // the program's opening asks the OS for the kept setting
    w.opened();
    // (and the joined network's strength: R942)
    assert_eq!(asks(&mut w), [Ask::WifiDoze(None), Ask::WifiInfo]);
    // the OS answers what it keeps
    w.radio_note(Note::WifiDoze(Doze::Off));
    assert_eq!(w.doze, Doze::Off);
    // a tap on the row steps Off -> Auto and keeps it
    tap_hit(&mut w, Hit::Doze);
    assert_eq!(asks(&mut w), [Ask::WifiDoze(Some(Doze::Auto))]);
    // the D-pad reaches the same row, and Action steps Auto -> On
    assert!(
        walk(&mut w).contains(&Hit::Doze),
        "the D-pad never reached Power save"
    );
    let mut steps = 0;
    while !w
        .focus
        .point()
        .is_some_and(|p| w.nav.at(p.0, p.1) == Some(Hit::Doze))
    {
        w.event(Event::Key(Key::Up), &ctx());
        draw(&mut w);
        steps += 1;
        assert!(steps < 60, "Power save not focused walking up");
    }
    w.event(Event::Key(Key::Enter), &ctx());
    assert_eq!(asks(&mut w), [Ask::WifiDoze(Some(Doze::On))]);
    // and round to Off
    tap_hit(&mut w, Hit::Doze);
    assert_eq!(asks(&mut w), [Ask::WifiDoze(Some(Doze::Off))]);
}

/// Wi-Fi off on a low battery (rp_wifi::low): a switch-on the OS refuses
/// for the battery puts the switch back to OFF and says why on its row,
/// with nothing left trying.
#[test]
fn a_switch_on_refused_for_the_battery_goes_back_and_says_why() {
    let mut w = Wireless::new(Layout::Tabs, false, false);
    w.show_tab(Radio::WiFi);
    draw(&mut w);
    tap_hit(&mut w, Hit::Switch(Radio::WiFi));
    assert_eq!(asks(&mut w), [radio::Ask::WifiPower(true)]);
    w.radio_note(radio::Note::WifiRefused(radio::WifiWhy::LowBattery));
    w.radio_note(radio::Note::Radios {
        wifi: false,
        bt: false,
    });
    assert!(shows(
        &mut w,
        b"Off: the battery is low, dock it to turn it on"
    ));
    assert!(shows(&mut w, b"OFF"));
    // docked, the OS turns it back on: the reason goes
    w.radio_note(radio::Note::Radios {
        wifi: true,
        bt: false,
    });
    assert!(!shows(
        &mut w,
        b"Off: the battery is low, dock it to turn it on"
    ));
    // turned off by hand later: the plain words, not the battery's
    w.radio_note(radio::Note::Radios {
        wifi: false,
        bt: false,
    });
    assert!(shows(&mut w, b"Off: the radio sleeps"));
}

/// Kit os-0041: after the radio went off and on, the A50's row from the
/// last search stayed and its pairing asked a number the new search never
/// gave ("no such device in the search", five times). A new search, or the
/// radio off, lets the old search's rows go; paired ones stay.
#[test]
fn an_old_searchs_rows_go_with_a_new_search_or_the_radio_off() {
    let found = |w: &mut Wireless, id: u8, name: &[u8], paired: bool| {
        let mut n = [0u8; 32];
        n[..name.len()].copy_from_slice(name);
        w.radio_note(radio::Note::Found {
            id,
            name: n,
            len: name.len() as u8,
            kind: radio::Kind::Headset,
            paired,
            connected: false,
        });
    };
    let mut w = Wireless::sample(Layout::Tabs);
    w.show_tab(Radio::Bluetooth);
    let kept = |w: &Wireless| {
        w.devs()
            .filter(|d| d.id != NO_ID)
            .map(|d| d.id)
            .collect::<Vec<_>>()
    };
    tap_hit(&mut w, Hit::Pair);
    found(&mut w, 3, b"A50", false);
    found(&mut w, 0x80, b"Headset", true);
    w.radio_note(radio::Note::SearchDone);
    assert!(kept(&w).contains(&3));
    // the radio off: the search's row goes, the paired one stays
    w.radios(w.wifi, false);
    assert_eq!(kept(&w), [0x80]);
    // on again and a new search: only what it finds
    w.radios(w.wifi, true);
    found(&mut w, 1, b"Other", false);
    tap_hit(&mut w, Hit::Pair);
    assert_eq!(kept(&w), [0x80]);
}

/// The owner's run today-0174 (2026-12-18): Wi-Fi off three times from
/// taps on its row, on again seconds later. A tap on the row's words leaves
/// the radio as it is; the switch itself still turns it off.
#[test]
fn a_tap_on_the_wifi_rows_words_leaves_wifi_on() {
    let mut w = Wireless::sample(Layout::OnePage);
    draw(&mut w);
    let sw = w.hits.find(Hit::Switch(Radio::WiFi)).expect("the switch");
    let (x, y) = (MARGIN + 40, sw.y + sw.h / 2);
    let cx = ctx();
    w.event(Event::PenDown { x, y }, &cx);
    w.event(Event::PenUp { x, y }, &cx);
    assert!(w.wifi, "a tap on \"Wi-Fi\" left the radio on");
    assert!(sw.x > MARGIN + WIDE / 2, "the switch alone: {sw:?}");
    tap_hit(&mut w, Hit::Switch(Radio::WiFi));
    assert!(!w.wifi, "the switch still turns it off");
}

/// The owner 2026-12-21 (kit 6b961e70: the controller twice in MY
/// DEVICES, "Controller" and "Wireless Controller"): a bond's unnamed note
/// joins the paired row of its kind still under the search's number.
#[test]
fn a_bond_s_unnamed_note_joins_the_paired_row_not_a_second_one() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    let mut found = Dev::new(b"Wireless Controller", Kind::Controller, true, false, None);
    found.id = 2;
    w.found(found);
    let mut bond = Dev::new(b"", Kind::Controller, true, false, None);
    bond.id = 0x80;
    w.found(bond);
    let rows: Vec<_> = w.devs.iter().flatten().filter(|d| d.paired).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].id, rows[0].name()),
        (0x80, &b"Wireless Controller"[..])
    );
}

/// The owner 2026-12-21 (kit 91a5e181: the controller twice again): paired
/// afresh over its own bond from start-up, the pairing's row takes the bond's
/// number and the start-up row goes: one row.
#[test]
fn a_device_paired_afresh_over_its_own_bond_is_one_row() {
    let mut w = Wireless::new(Layout::Tabs, true, true);
    let note = |w: &mut Wireless, id: u8, name: &[u8], paired: bool| {
        let mut n = [0u8; 32];
        n[..name.len()].copy_from_slice(name);
        w.radio_note(radio::Note::Found {
            id,
            name: n,
            len: name.len() as u8,
            kind: radio::Kind::Controller,
            paired,
            connected: false,
        });
    };
    note(&mut w, 0x80, b"", true);
    note(&mut w, 3, b"Wireless Controller", false);
    let row = w
        .devs
        .iter()
        .position(|d| d.is_some_and(|d| d.id == 3))
        .unwrap();
    w.numbered = Some(row as u8);
    note(&mut w, 0x80, b"", true);
    let rows: Vec<_> = w.devs.iter().flatten().filter(|d| d.paired).collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name(), b"Wireless Controller");
}
