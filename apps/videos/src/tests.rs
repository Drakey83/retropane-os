//! Videos driven as the D-pad and the stylus drive it, the shell's answers
//! made here.

extern crate std;

use super::*;
use rp_app::{Fonts, Look, Now, PanelArt, Shapes};
use rp_draw::pics::Pics;
use rp_draw::{Font, Image};
use std::boxed::Box;
use std::string::String;
use std::vec;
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
    blank: &ART,
};

/// The app and the shell that answers it.
struct Rig {
    app: &'static mut Videos,
    cx: Ctx<'static, 'static>,
    /// Every word said to the player but its state.
    said: Vec<String>,
    state: String,
    list: String,
    /// The bar's rows sent, and their bytes.
    bars: Vec<(String, usize)>,
}

const LIST: &str = "4 0 7\n\
    2|+|760|640|360|25|Harbor at Dusk.avi\n\
    0|+|5043|480|272|30|Night Train.mp4\n\
    3|-|!This player has no H.264|Phone clip.mp4\n\
    1|-|?|Unseen.avi";

impl Rig {
    fn new() -> Self {
        let words = Pics::words(&kit::PIC_CLASSES);
        let block: &'static mut [Argb] = Box::leak(vec![0; words].into_boxed_slice());
        let cx = Ctx {
            fonts: &FONTS,
            look: &LOOK,
            now: Now {
                day: 19_723,
                minute: 720,
            },
            pics: Some(Box::leak(Box::new(Pics::new(block, &kit::PIC_CLASSES)))),
            forecast: &[],
            us: true,
            clock12: true,
            utc_offset: 0,
            shapes: Box::leak(Box::new(Shapes::new())),
            clip: Box::leak(Box::new(RefCell::new(Text::EMPTY))),
            pim: None,
            ms: 10_000,
            levels: None,
            motion: rp_app::system::Motion::Full,
        };
        Self {
            app: make_in(Box::leak(Box::new_uninit()), System::DEFAULT),
            cx,
            said: vec![],
            state: "h 2 292000 760000 0 7".into(),
            list: LIST.into(),
            bars: vec![],
        }
    }

    /// Opened, its list read, the film held up at 4:52 of 12:40.
    fn opened() -> Self {
        let mut r = Self::new();
        r.serve();
        assert_eq!(r.said, ["last"]);
        r.said.clear();
        r.draw();
        r
    }

    /// The shell's lanes until neither asks.
    fn serve(&mut self) {
        for _ in 0..40 {
            let mut any = false;
            if self.app.player_waits() {
                let a = self.app.player_ask().unwrap();
                assert_eq!(a.what, b"CARDFILM");
                let w = String::from_utf8(a.arg.get().to_vec()).unwrap();
                // The shell's answer to `full` is already as asked.
                if let Some(on) = w.strip_prefix("full ") {
                    let mut f: Vec<&str> = self.state.splitn(6, ' ').collect();
                    f[4] = on;
                    self.state = f.join(" ");
                }
                if w != "state" {
                    self.said.push(w);
                }
                let s = self.state.clone();
                self.app.net_answer(true, s.as_bytes(), &self.cx);
                any = true;
            }
            if let Some(a) = self.app.card_ask() {
                let arg = String::from_utf8(a.arg.get().to_vec()).unwrap();
                match a.what {
                    b"CARDFILMS" => {
                        let l = self.list.clone();
                        self.app.net_answer(true, l.as_bytes(), &self.cx);
                    }
                    b"CARDFILMPIC" => {
                        self.app.net_answer(true, &[0x55; 10368], &self.cx);
                    }
                    _ => {
                        let (mut at, mut b) = (0, [0; 1000]);
                        loop {
                            let n = self.app.net_body(at, &mut b, &self.cx);
                            if n == 0 {
                                break;
                            }
                            at += n;
                        }
                        self.bars.push((arg, at));
                        self.app.net_answer(true, b"", &self.cx);
                    }
                }
                any = true;
            }
            if !any {
                return;
            }
        }
        panic!("it never stops asking");
    }

    fn event(&mut self, e: Event) -> Reply {
        self.app.event(e, &self.cx)
    }

    fn key(&mut self, k: Key) -> Reply {
        let r = self.event(Event::Key(k));
        self.serve();
        r
    }

    fn tap(&mut self, x: u16, y: u16) {
        self.event(Event::PenDown { x, y });
        self.event(Event::PenUp { x, y });
        self.serve();
    }

    /// `ms` of ticks.
    fn wait(&mut self, ms: u32) {
        for _ in 0..ms / 30 {
            self.cx.ms += 30;
            self.event(Event::Tick);
            self.serve();
        }
    }

    fn draw(&mut self) -> Box<Frame> {
        let mut f = Box::new(Frame::new());
        rp_app::guard::draw_through(&mut *self.app, &mut f, &self.cx);
        f
    }

    fn words(&mut self) -> Vec<String> {
        let f = self.draw();
        f.cmds()
            .filter_map(|c| match *c {
                Cmd::Text { text, .. } => {
                    Some(String::from_utf8_lossy(f.text_of(text)).into_owned())
                }
                _ => None,
            })
            .collect()
    }

    fn full(&mut self) {
        self.state = "p 2 292000 760000 0 7".into();
        self.key(Key::SoftRight);
        self.state = "p 2 292000 760000 1 7".into();
        self.wait(300);
        assert!(self.app.whole());
        self.said.clear();
        self.bars.clear();
    }

    /// A touch on the full screen, where the eye sees it.
    fn held(x: u16, y: u16) -> (u16, u16) {
        (y, 639 - x)
    }
}

fn mid(r: Rect) -> (u16, u16) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn page_key(k: BarKey) -> (u16, u16) {
    let (x, y) = mid(bar::PAGE.rect(k));
    (BAR.x + x, BAR.y + y)
}

#[test]
fn it_opens_on_the_film_last_seen_and_lists_the_others_after_it() {
    let mut r = Rig::opened();
    let w = r.words();
    assert!(w.contains(&"Harbor at Dusk, 4:52 of 12:40".into()), "{w:?}");
    let at = |s: &str| w.iter().position(|t| t == s);
    assert!(at("Night Train") < at("Phone clip"));
    assert!(at("480 x 272, 30 fps").is_some() && at("1:24:03").is_some());
    assert!(at("This player has no H.264").is_some());
    assert!(at("Harbor at Dusk").is_none(), "the one open is above");
}

/// The page's bar as a renderer reads it: read, a picture is final, and the
/// next is a new one of the same place (the emulator's first run stood at
/// the bar's first picture for good).
#[test]
fn the_pages_bar_moves_on_once_it_has_been_shown() {
    let mut r = Rig::opened();
    let shown = |r: &mut Rig| -> Vec<Argb> {
        let f = r.draw();
        let pic = f.cmds().find_map(|c| match *c {
            Cmd::Pic { pic, .. } if (pic.w, pic.h) == bar::PAGE.size => Some(pic),
            _ => None,
        });
        let pics = r.cx.pics.unwrap();
        pics.read(pic.unwrap(), <[Argb]>::to_vec).unwrap()
    };
    let first = shown(&mut r);
    assert!(shown(&mut r) == first, "nothing changed");
    r.state = "h 2 600000 760000 0 7".into();
    r.wait(2_000);
    let later = shown(&mut r);
    assert!(later != first, "its bead and time");
    r.state = "p 2 600000 760000 0 7".into();
    r.wait(2_000);
    assert!(shown(&mut r) != later, "its key");
}

/// R1111: the log grades what a page moves by itself where the page says it
/// moves ([`Program::quick`]). A film playing and a list filling with its
/// pictures don't: a film has its own pace.
#[test]
fn a_playing_film_and_a_filling_list_are_no_movement_of_the_page() {
    let mut r = Rig::new();
    for _ in 0..40 {
        // The list as it fills, one answer a step.
        if let Some(a) = r.app.card_ask() {
            let said = if a.what == b"CARDFILMS" {
                r.list.clone().into_bytes()
            } else {
                vec![0x55; 10368]
            };
            r.app.net_answer(true, &said, &r.cx);
        }
        r.cx.ms += 30;
        r.event(Event::Tick);
        r.draw();
        assert!(!r.app.quick(), "a list filling");
    }
    r.serve();
    r.state = r.state.replacen('h', "p", 1);
    for _ in 0..100 {
        r.wait(30);
        r.draw();
        assert!(!r.app.quick(), "a film playing");
    }
}

#[test]
fn what_is_read_once_is_not_asked_again() {
    let mut r = Rig::opened();
    let mut asks = 0;
    for _ in 0..100 {
        r.cx.ms += 30;
        r.event(Event::Tick);
        r.draw();
        asks += u32::from(r.app.card_ask().is_some());
    }
    assert_eq!(asks, 0);
    // A film with no picture kept is not asked about; a list that moved on
    // is read again, once.
    r.state = "h 2 292000 760000 0 8".into();
    r.list = LIST.replace("4 0 7", "4 0 8");
    r.app.player_ask();
    let s = r.state.clone();
    r.app.net_answer(true, s.as_bytes(), &r.cx);
    assert_eq!(r.app.card_ask().unwrap().what, b"CARDFILMS");
}

#[test]
fn the_keys_say_what_is_wanted() {
    let mut r = Rig::opened();
    let (x, y) = page_key(BarKey::Go);
    r.tap(x, y);
    assert_eq!(r.said, ["go 1"]);
    let (x, y) = page_key(BarKey::Back);
    r.tap(x, y);
    let (x, y) = page_key(BarKey::Next);
    r.tap(x, y);
    assert_eq!(r.said[1..], ["seek 0", "open 0"]);
    // The film before, from its first seconds: round past the one that
    // can't play.
    r.state = "p 2 1000 760000 0 7".into();
    r.wait(300);
    let (x, y) = page_key(BarKey::Back);
    r.tap(x, y);
    assert_eq!(r.said[3..], ["open 1"]);
}

#[test]
fn a_drag_on_the_seek_bar_shows_its_time_at_once_and_asks_for_the_newest() {
    let mut r = Rig::opened();
    let seek = bar::PAGE.rect(BarKey::Seek);
    let y = BAR.y + seek.y + 9;
    r.event(Event::PenDown { x: 60, y });
    for x in 61..240 {
        r.event(Event::PenMove { x, y: y + 60 });
    }
    // (450 - 18) wide from x 25: x 239 is 497 thousandths
    let part = bar::PAGE.part(239 - BAR.x);
    let ms = 760_000 * u32::from(part) / 1000;
    let w = r.words();
    assert!(w[0].len() + w[1].len() > 0);
    let want = Line::<64>::NEW
        .s(b"Harbor at Dusk, ")
        .time(ms / 1000)
        .s(b" of 12:40");
    let want = String::from_utf8(want.0.get().to_vec()).unwrap();
    assert!(w.contains(&want), "{want}: {w:?}");
    r.serve();
    assert_eq!(r.said, [std::format!("drag {ms}")]);
    r.event(Event::PenUp { x: 239, y });
    r.serve();
    assert_eq!(r.said[1..], [std::format!("seek {ms}")], "let go there");
}

#[test]
fn a_tap_on_any_film_opens_it_one_refused_before_too() {
    let mut r = Rig::opened();
    r.tap(200, VIEW.y + ROW + 30);
    assert_eq!(r.said, ["open 3"], "tried again");
    let mut r = Rig::opened();
    r.tap(200, VIEW.y + 30);
    assert_eq!(r.said, ["open 0"]);
}

#[test]
fn a_film_that_failed_says_why() {
    let mut r = Rig::opened();
    r.state = "x 3 0 0 0 7\nThe film is damaged".into();
    r.wait(300);
    let (x, y) = page_key(BarKey::Go);
    r.tap(x, y);
    assert!(r.said.is_empty(), "nothing to play");
    let w = r.words();
    assert!(w.contains(&"This film can't be played".into()));
    assert!(w.contains(&"The film is damaged".into()));
    assert_eq!(r.app.softkeys(), ("Back", ""));
}

#[test]
fn with_no_films_it_says_where_to_put_them() {
    let mut r = Rig::new();
    r.state = "- 0 0 0 0 1".into();
    r.list = "0 1 1".into();
    r.serve();
    assert!(r.words().contains(&"Looking for films on the cards".into()));
    (r.state, r.list) = ("- 0 0 0 0 2".into(), "0 0 2".into());
    r.wait(300);
    let w = r.words();
    assert!(w.contains(&"No films on the cards".into()), "{w:?}");
    assert!(w.contains(&"Put AVI or MP4 films on the SD Card".into()));
}

#[test]
fn the_d_pad_reaches_everything_on_the_page() {
    let mut r = Rig::opened();
    let mut met = vec![];
    let mut go = |r: &mut Rig, k| {
        let a = r.key(k);
        r.draw();
        met.push(r.app.focus.unwrap());
        a
    };
    go(&mut r, Key::Down);
    for k in [Key::Left, Key::Right, Key::Right, Key::Right, Key::Right] {
        go(&mut r, k);
    }
    for k in [Key::Up, Key::Up, Key::Down, Key::Down] {
        go(&mut r, k);
    }
    for _ in 0..3 {
        go(&mut r, Key::Down);
    }
    let last = go(&mut r, Key::Down);
    assert_eq!(last, Reply::Nothing, "past the last row: the shell's");
    for k in KEYS.into_iter().chain([BarKey::Seek]) {
        assert!(met.contains(&Spot::Bar(k)), "{k:?}");
    }
    for s in [Spot::Film, Spot::Row(0), Spot::Row(3), Spot::Row(1)] {
        assert!(met.contains(&s), "{s:?}");
    }
    // The last row is on the page, whole.
    let long = 3 * ROW + 2 * RIM; // the glass moves with the rows
    assert_eq!(r.app.list.offset(), i32::from(long - VIEW.h));
    // Up out of the top is the shell's too (Start).
    r.app.focus = Some(Spot::Film);
    r.key(Key::Up);
    assert_eq!(r.app.focus, Some(Spot::More));
    assert_eq!(r.key(Key::Up), Reply::Nothing);
    // Left and right on the seek bar are ten seconds.
    r.said.clear();
    r.app.focus = Some(Spot::Bar(BarKey::Seek));
    r.key(Key::Right);
    r.key(Key::Left);
    assert_eq!(r.said, ["seek 302000", "seek 282000"]);
}

#[test]
fn back_leaves_the_full_screen_first_then_the_app() {
    let mut r = Rig::opened();
    r.full();
    assert_eq!(r.key(Key::SoftLeft), Reply::Animate);
    assert!(!r.app.whole());
    assert_eq!(r.said, ["full 0"]);
    r.state = "p 2 292000 760000 0 7".into();
    r.wait(300);
    assert_eq!(r.key(Key::SoftLeft), Reply::Close);
}

#[test]
fn the_film_itself_tapped_is_the_whole_screen() {
    let mut r = Rig::opened();
    r.tap(240, 200);
    assert!(r.app.whole());
    assert_eq!(r.said, ["full 1", "bar 1"]);
    assert_eq!(r.bars[0], ("0 80".into(), 616 * 80 * 2));
}

#[test]
fn the_shell_taking_the_screen_back_ends_the_full_screen() {
    let mut r = Rig::opened();
    r.full();
    r.state = "p 2 292000 760000 0 7".into();
    r.wait(300);
    assert!(!r.app.whole());
}

#[test]
fn the_full_screens_bar_hides_by_itself_and_a_touch_only_brings_it_back() {
    let mut r = Rig::opened();
    r.full();
    r.wait(3_300);
    assert_eq!(r.said, ["bar 0"]);
    assert!(r.bars.is_empty(), "nothing painted for the same second");
    r.said.clear();
    // On the key that would pause: only the bar comes.
    let (x, y) = mid(bar::FULL.rect(BarKey::Go));
    let (x, y) = Rig::held(12 + x, 388 + y);
    r.tap(x, y);
    assert_eq!(r.said, ["bar 1"]);
    r.tap(x, y);
    assert_eq!(r.said, ["bar 1", "go 0"]);
    // Held up it stays.
    r.state = "h 2 292000 760000 1 7".into();
    r.wait(6_000);
    assert_eq!(r.said.len(), 2);
    // Playing, a tap on the film puts it away.
    r.state = "p 2 292000 760000 1 7".into();
    r.wait(300);
    r.said.clear();
    r.wait(0);
    if !r.app.bar_up {
        r.tap(10, 10);
        r.said.clear();
    }
    r.tap(10, 10);
    assert_eq!(r.said, ["bar 0"]);
}

#[test]
fn the_turned_d_pad_moves_as_the_eye_sees() {
    let mut r = Rig::opened();
    r.full();
    r.app.focus = Some(Spot::Bar(BarKey::Go));
    // The pad's Up is the film's right.
    r.key(Key::Up);
    assert_eq!(r.app.focus, Some(Spot::Bar(BarKey::Next)));
    r.key(Key::Left);
    assert_eq!(r.app.focus, Some(Spot::Bar(BarKey::Seek)));
    r.key(Key::Up);
    assert_eq!(r.said, ["seek 302000"]);
    r.key(Key::Right);
    assert_eq!(r.app.focus, Some(Spot::Bar(BarKey::Go)));
    // Down has nothing in full screen: the focus stays.
    r.key(Key::Right);
    assert_eq!(r.app.focus, Some(Spot::Bar(BarKey::Go)));
}

#[test]
fn a_drag_in_full_screen_follows_the_stylus_up_the_panel() {
    let mut r = Rig::opened();
    r.full();
    let (x, y) = Rig::held(12 + 72 + 9, 388 + 12);
    r.event(Event::PenDown { x, y });
    r.serve();
    let (x, y) = Rig::held(12 + 72 + 472 - 9, 200);
    r.event(Event::PenMove { x, y });
    r.event(Event::PenUp { x, y });
    r.serve();
    assert_eq!(r.said, ["drag 0", "seek 760000"]);
    // Only the strip with the seek bar and the times was sent again.
    assert!(!r.bars.is_empty());
    for (rows, bytes) in &r.bars {
        assert_eq!(rows, "4 24");
        assert_eq!(*bytes, 616 * 20 * 2);
    }
}

#[test]
fn the_volume_slider_comes_for_a_tap_and_goes_by_itself() {
    let mut r = Rig::opened();
    let (x, y) = page_key(BarKey::Sound);
    r.tap(x, y);
    assert_eq!(r.said, ["foot 10"], "the film lends the rows under it");
    r.said.clear();
    r.wait(300);
    let (at, up) = level(25);
    r.tap(at, up);
    assert_eq!(r.app.change(), Some(Change::Volume(25)));
    assert!(r.said.is_empty(), "the film stays where it is");
    r.wait(900);
    assert_eq!(
        r.app.level_up(),
        Some(bar::STEPS),
        "a second after the lift"
    );
    r.wait(400);
    assert!(r.app.sound.is_none(), "and gone");
    assert_eq!(r.said, ["foot 0"], "the film has its rows again");
    // untouched it goes after three
    r.tap(x, y);
    r.wait(2_900);
    assert!(r.app.sound.is_some());
    r.wait(400);
    assert!(r.app.sound.is_none());
}

/// Where volume `v` is on the page's slider.
fn level(v: u16) -> (u16, u16) {
    let x = BAR.x + bar::PAGE.level.0 + 11 + 9 + (v * bar::LEVEL_LONG).div_ceil(100);
    (x, BAR.y - 4)
}

/// Pressed on the speaker and pulled in one go: the volume goes from where
/// it was, and never leaps to where the finger is.
#[test]
fn the_speaker_pulls_the_slider_and_the_finger_holds_it() {
    let mut r = Rig::opened();
    let was = r.app.volume;
    let (x, y) = page_key(BarKey::Sound);
    r.event(Event::PenDown { x, y });
    r.event(Event::PenMove { x: x - 3, y });
    assert!(r.app.sound.is_none(), "a finger's tremble is a tap");
    r.event(Event::PenMove { x: x - 31, y });
    assert_eq!(r.app.volume, was - 20);
    r.wait(6_000);
    assert!(r.app.sound.is_some(), "held, it stays");
    r.event(Event::PenMove { x: x - 62, y: 600 });
    assert_eq!(r.app.volume, was - 40, "off it too, over the list");
    r.event(Event::PenUp { x: x - 62, y: 600 });
    r.wait(1_300);
    assert!(r.app.sound.is_none());
    assert!(!r.app.list.scroll.held(), "the list never had it");
}

/// What the slider covers takes no touch; what it leaves of Pause does.
#[test]
fn under_the_slider_nothing_is_tapped_and_round_it_all_is() {
    let mut r = Rig::opened();
    let (sx, sy) = page_key(BarKey::Sound);
    r.tap(sx, sy);
    r.said.clear();
    let go = bar::PAGE.rect(BarKey::Go);
    r.tap(BAR.x + go.x + 25, BAR.y + 22);
    assert!(r.said.is_empty(), "its foot is the slider's");
    r.wait(100);
    r.tap(BAR.x + go.x + 25, BAR.y + go.bottom() - 6);
    assert!(r.said.contains(&"go 1".into()), "{:?}", r.said);
    assert!(
        r.app.sound.is_none(),
        "a tap beside it puts it away at once"
    );
    // the time bar beside it
    r.tap(sx, sy);
    r.said.clear();
    r.tap(BAR.x + 60, BAR.y + 8);
    assert!(
        r.said.iter().any(|s| s.starts_with("seek ")),
        "{:?}",
        r.said
    );
    assert!(r.app.sound.is_none());
    // its key again puts it away
    r.tap(sx, sy);
    r.tap(sx, sy);
    assert!(r.app.sound.is_none());
    // the number is no place on the groove
    r.tap(sx, sy);
    let v = r.app.volume;
    r.tap(BAR.x + bar::PAGE.level.0 + 220, BAR.y - 4);
    assert_eq!(r.app.volume, v);
}

/// It fades in and out by steps; with no movement it is there and gone.
#[test]
fn the_slider_fades_unless_nothing_may_move() {
    let mut r = Rig::opened();
    let (x, y) = page_key(BarKey::Sound);
    r.tap(x, y);
    let mut ups = vec![];
    for _ in 0..8 {
        ups.push(r.app.level_up().unwrap());
        assert_eq!(r.app.quick(), ups.last() < Some(&bar::STEPS));
        r.wait(30);
    }
    assert!(
        ups.is_sorted() && ups[0] == 0 && ups[7] == bar::STEPS,
        "{ups:?}"
    );
    r.tap(x, y);
    r.cx.motion = rp_app::system::Motion::None;
    r.tap(x, y);
    assert_eq!(r.app.level_up(), Some(bar::STEPS));
    r.wait(2_970);
    assert_eq!(r.app.level_up(), Some(bar::STEPS));
    r.wait(60);
    assert!(r.app.sound.is_none());
}

/// The full screen's: over the same keys, on the bar's own plane.
#[test]
fn the_full_screen_s_slider_lies_on_its_bar() {
    let mut r = Rig::opened();
    r.app.set_full(true);
    r.serve();
    r.app.focus = Some(Spot::Bar(BarKey::Sound));
    r.app.act(Spot::Bar(BarKey::Sound));
    r.wait(300);
    assert_eq!(
        r.app.painted.unwrap().level,
        Some((r.app.volume, bar::STEPS))
    );
    assert!(
        !r.said.iter().any(|s| s.starts_with("foot")),
        "{:?}",
        r.said
    );
    let rows = bar::FULL.level.1 + bar::LEVEL.1 as i16;
    assert!(bar::FULL.level.1 >= 0 && rows <= bar::FULL.size.1 as i16);
    r.wait(3_300);
    assert_eq!(r.app.painted.unwrap().level, None);
    assert!(r.app.bar_up, "its bar stays under it");
}

/// Finding 15: with the Sound key's level up, the D-pad on it moves the
/// volume, never the film.
#[test]
fn the_d_pad_on_the_sound_key_is_the_volumes() {
    let mut r = Rig::opened();
    let (x, y) = page_key(BarKey::Sound);
    r.tap(x, y);
    r.app.focus = Some(Spot::Bar(BarKey::Sound));
    assert!(r.app.sound.is_some(), "its level is up");
    r.key(Key::Right);
    let Some(Change::Volume(up)) = r.app.change() else {
        panic!("no change of the volume");
    };
    r.key(Key::Left);
    let Some(Change::Volume(down)) = r.app.change() else {
        panic!("no change of the volume");
    };
    assert!(up > down, "{up}, {down}");
    assert_eq!(r.said, ["foot 10"], "the film stays where it is");
    assert_eq!(r.app.focus, Some(Spot::Bar(BarKey::Sound)));
}

#[test]
fn the_menu_has_its_room_from_the_film_and_the_pages_all_of_it() {
    let mut r = Rig::opened();
    r.state = "p 2 292000 760000 0 7".into();
    r.wait(300);
    r.app.focus = Some(Spot::More);
    r.key(Key::Enter);
    let free = FILM.bottom() - Menu::sheet(0).bottom();
    assert_eq!(r.said, [std::format!("room {free}")]);
    r.said.clear();
    r.draw();
    // Settings: the film held up, unseen; the second row stepped.
    r.key(Key::Enter);
    assert_eq!(r.said, ["room 0", "go 0"]);
    r.draw();
    for k in [Key::Down, Key::Down, Key::Enter] {
        r.key(k);
    }
    assert_eq!(r.app.prefs, [0, 1, 0]);
    assert_eq!(r.app.softkeys(), ("Back", ""));
    r.said.clear();
    assert_eq!(r.key(Key::SoftLeft), Reply::Animate);
    assert_eq!(r.said, ["room 270"]);
}

#[test]
fn a_film_that_ends_is_followed_by_the_next_when_set_to() {
    let mut r = Rig::opened();
    let end = |r: &mut Rig, n: u8| {
        r.said.clear();
        r.state = std::format!("p {n} 759000 760000 0 7");
        r.wait(300);
        r.state = std::format!("e {n} 760000 760000 0 7");
        r.wait(300);
        r.said.clone()
    };
    assert!(end(&mut r, 2).is_empty(), "stops, as set at first");
    // (the player told too: minimized, an end is its to follow)
    r.app.prefs[0] = 1;
    r.wait(300);
    assert_eq!(r.said, ["after 1"]);
    assert_eq!(end(&mut r, 2), ["open 0"]);
    // Past the one that can't play; and the last one ends there.
    assert_eq!(end(&mut r, 0), ["open 1"]);
    assert!(end(&mut r, 1).is_empty());
    r.app.prefs[0] = 2;
    r.wait(300);
    assert_eq!(end(&mut r, 1), ["seek 0", "go 1"]);
}

#[test]
fn films_open_in_full_screen_when_set_to() {
    let mut r = Rig::opened();
    r.app.prefs[1] = 1;
    r.tap(200, VIEW.y + 30);
    assert_eq!(r.said, ["open 0", "full 1", "bar 1"]);
    assert!(r.app.whole());
}

#[test]
fn every_part_of_the_bars_glass_is_somebodys() {
    for lay in [&bar::PAGE, &bar::FULL] {
        for k in KEYS.into_iter().chain([BarKey::Seek]) {
            let (x, y) = mid(lay.rect(k));
            assert_eq!(lay.at(x, y), Some(k));
        }
        assert_eq!(lay.part(0), 0);
        assert_eq!(lay.part(lay.size.0), 1000);
        // The times lie in the strip that is painted for them.
        let s = lay.strip();
        assert!(s.contains(&lay.seek.1) && s.contains(&(lay.seek.1 + 17)));
    }
}

#[test]
fn a_garbled_answer_changes_nothing() {
    let mut r = Rig::opened();
    for b in [
        &b""[..],
        b"p",
        b"p 300 1 2 3 4",
        b"q 1 1 1 1 1",
        b"\xFF\xFE",
    ] {
        r.cx.ms += 300;
        r.event(Event::Tick);
        r.app.player_ask();
        r.app.net_answer(true, b, &r.cx);
        assert_eq!(r.app.state.at, 292_000);
    }
    let mut f = Box::new_uninit();
    let f = Films::make(&mut f);
    for b in [
        &b"9999 0 1\n1|+|x|\n|||||\n300|-|?|a\n2|-|!w|n"[..],
        b"",
        b"5",
    ] {
        f.take(0, b);
        assert!(f.n <= MOST_FILMS);
    }
}

const MOST_FILMS: usize = films::MOST;

#[test]
fn a_full_screen_that_cant_be_had_says_so_while_the_film_plays_on() {
    let mut r = Rig::opened();
    r.full();
    let why = "The screen was busy. Try full screen again";
    r.state = std::format!("p 2 292000 760000 0 7\n{why}");
    r.wait(600);
    assert!(!r.app.whole());
    let w = r.words();
    assert!(w.contains(&why.into()), "{w:?}");
    assert!(r.said.contains(&std::format!("room {}", FILM.h - NOTE)));
    // Gone by itself, though the shell's answer still has it.
    r.wait(NOTE_MS + 600);
    assert!(!r.words().contains(&why.into()));
    assert_eq!(r.said.last().unwrap(), &std::format!("room {}", FILM.h));
}

/// A stroke as a hand makes one: across, wandering up and down, from `y`.
fn stroke(r: &mut Rig, y: u16) {
    r.said.clear();
    for k in 0..=20u16 {
        let (x, y) = (100 + 10 * k, y + [0, 3, 7, 4, 11, 6, 2][usize::from(k) % 7]);
        r.event(if k == 0 {
            Event::PenDown { x, y }
        } else {
            Event::PenMove { x, y }
        });
        r.serve();
    }
    r.event(Event::PenUp { x: 300, y });
    r.serve();
}

/// The user on the X51v, kit 21. The bar took the stylus over 22 rows:
/// begun a little over it a stroke did nothing, or was a tap on the film.
#[test]
fn a_crooked_stroke_begun_near_the_bar_drags_it() {
    let line = BAR.y + 10;
    for y in line - 24..line + 24 {
        let mut r = Rig::opened();
        stroke(&mut r, y);
        assert!(
            r.said.iter().filter(|s| s.starts_with("drag ")).count() > 10,
            "begun at {y}, the bar at {line}: {:?}",
            r.said
        );
        let end = r.said.last().unwrap();
        assert!(end.starts_with("seek "), "let go: {end}");
        assert!(r.said.iter().all(|s| s.starts_with("drag ") || s == end));
    }
    // The film keeps the rest of its rows.
    let mut r = Rig::opened();
    r.tap(240, line - 30);
    assert_eq!(r.said, ["full 1", "bar 1"]);
}

/// A lift off the page never reaches the app: the next touch is a new one.
#[test]
fn a_touch_that_lost_its_lift_takes_nothing_from_the_next() {
    let more = rp_app::menu::MORE;
    for (x, y) in [
        (200, VIEW.y + 30),
        (more.x + 9, more.y + 9),
        (200, BAR.y + 10),
    ] {
        let mut r = Rig::opened();
        r.event(Event::PenDown { x, y });
        r.serve();
        stroke(&mut r, BAR.y + 10);
        assert!(
            r.said.iter().any(|s| s.starts_with("drag ")),
            "{:?}",
            r.said
        );
        assert!(r.said.last().unwrap().starts_with("seek "));
    }
}

/// The film waits while it is dragged: however that ends, it is let go on.
#[test]
fn a_drag_that_ends_another_way_lets_the_film_go_on() {
    let start = || {
        let mut r = Rig::opened();
        r.event(Event::PenDown {
            x: 200,
            y: BAR.y + 10,
        });
        r.serve();
        assert!(r.said.last().unwrap().starts_with("drag "));
        r.said.clear();
        r
    };
    let mut r = start();
    r.key(Key::SoftRight);
    assert!(
        r.said.iter().any(|s| s.starts_with("seek ")),
        "{:?}",
        r.said
    );
    // The sound's level comes up on the bar in the middle of it.
    let mut r = start();
    r.app.ms = r.cx.ms;
    r.app.show_level(None);
    r.event(Event::PenUp {
        x: 200,
        y: BAR.y + 10,
    });
    r.serve();
    assert!(
        r.said.iter().any(|s| s.starts_with("seek ")),
        "{:?}",
        r.said
    );
}
