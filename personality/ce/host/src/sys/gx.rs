//! `gx.dll` (GAPI): a game's own way to the screen and the buttons; and the
//! few calls of the shell's a game makes to have the screen to itself.
//!
//! Rule 0. GAPI hands a game the display's memory, and on every device made
//! after it that is a copy which the system sends to the display whole, a
//! pixel at a time. Here the game draws straight into the picture its
//! windows are drawn in, plain cached memory, and a frame is one pass to
//! the glass.

use alloc::vec::Vec;

use rp_ce_api::Dll;

use super::desk::desk;
use super::{Cx, gdi, library};
use crate::windows::Rect;

/// Past the four ways a program can be held: which it seems to be.
const GUESS: u32 = 4;

/// 5, 6 and 5 bits a color, in memory that can be read (`kfDirect565`).
const COLORS: u32 = 0x80;

/// What a structure given back is written to: the call's first word, a
/// place the compiler added before what the program gave.
fn give(cx: &Cx<'_>, words: &[u32]) -> u64 {
    cx.put(cx.n(0), words);
    u64::from(cx.n(0))
}

/// The frame as it is now to the glass.
fn show(cx: &Cx<'_>) {
    let s = gdi::screen(cx);
    // (it writes the glass's own pixels, so what it asked the buttons for is
    // all that hints which way it is held; one that never asked is taken for
    // sideways, as the full-screen games of the time were. Said as a guess:
    // the picture it leaves is looked at, `rp_last_scene::lies`)
    let upright = desk(cx, |d| d.upright);
    cx.m.held(GUESS + if upright { 1 } else { 4 });
    desk(cx, |d| d.touch(Rect::new(0, 0, s.w, s.h)));
    gdi::sent(cx);
}

/// The picture of a program that draws straight on the screen: what it was
/// when last looked at.
pub struct Still {
    /// A sum of its pixels, one in about 600.
    sum: u32,
    /// When it changed last, and when it was looked at.
    since: u32,
    looked: u32,
    /// The program's calls for a message since it changed.
    calls: u32,
    /// Changes in a row with one call between them.
    hasty: u32,
    /// What it is now isn't on the glass yet.
    owed: bool,
    /// The program gives 3D frames too, the last one when.
    solid: Option<u32>,
    /// They have begun, and what the screen holds beside them isn't known.
    begun: bool,
    /// Pictures that weren't as the one before, and when the log last told.
    drawn: (u32, u32),
}

/// How long a picture stands still before it is taken for a whole one, ms.
const STANDS: u32 = 6;

impl Still {
    /// Not looked at yet.
    pub const NEW: Self = Self {
        sum: 0,
        since: 0,
        looked: 0,
        calls: 0,
        hasty: 0,
        owed: false,
        solid: None,
        begun: false,
        drawn: (0, 0),
    };

    /// It is looked at, at `now`, `sum` what it is: whether it is to be seen.
    fn look(&mut self, now: u32, sum: u32) -> bool {
        if sum != self.sum {
            self.hasty = if self.calls <= 1 { self.hasty + 1 } else { 0 };
            (self.sum, self.since, self.calls, self.owed) = (sum, now, 0, true);
        }
        self.calls += 1;
        // (one that asks once a picture has it done each time it asks)
        self.owed && (self.hasty >= 3 || now.wrapping_sub(self.since) >= STANDS)
    }

    /// Whether what stands there, last seen on the glass at `shown`, goes
    /// there once more, for what the few pixels don't tell. Not while the
    /// picture moves: each one is shown anyway, and one shown twice took
    /// Pocket Duke3D 31 ms (X51v, 2026-12-30: ten shown a second, seven new).
    const fn again(&self, now: u32, shown: u32) -> bool {
        const MOST: u32 = 100;
        now.wrapping_sub(shown) >= MOST && now.wrapping_sub(self.since) >= MOST
    }
}

/// What a program that draws straight on the screen, and never says when a
/// frame is done, has there now: on Windows Mobile the glass is that memory,
/// so it is seen without a word, half-drawn pictures too: Duke Nukem 3D's
/// tints put the room up before the hands, the gun and the menu are in it,
/// and they were gone from one picture in two for as long as the tint lasted
/// (recorded in the emulator, 2026-12-30). So a picture is shown once it
/// stands still while the program asks for messages, waiting for its next.
///
/// Iterate: Windows Mobile shows all of it as it comes, the halves too; a
/// compositor of today asks the program to say when it is done. This one
/// never says, so its pixels are asked, a few of them, 500 times a second at
/// most; what the few don't show is seen in a tenth of a second at the
/// latest.
pub fn show_straight(cx: &Cx<'_>) {
    /// So long after a 3D frame the glass is still the 3D's, ms.
    const SOLID: u32 = 1000;
    if !desk(cx, |d| d.straight) {
        return;
    }
    let now = super::user::now(cx);
    let solid = desk(cx, |d| d.still.solid);
    if desk(cx, |d| core::mem::take(&mut d.still.begun)) {
        let sum = few(cx);
        desk(cx, |d| (d.still.sum, d.still.owed) = (sum, false));
    }
    if solid.is_some_and(|t| now.wrapping_sub(t) < SOLID) {
        return;
    }
    if desk(cx, |d| now.wrapping_sub(d.still.looked) < 2) {
        desk(cx, |d| d.still.calls += 1);
        return;
    }
    let sum = few(cx);
    // (those shown say little of its speed: one that stands still is shown ten
    // times a second all the same)
    let told = desk(cx, |d| {
        let (n, was) = &mut d.still.drawn;
        *n += u32::from(sum != d.still.sum);
        let all = *n >= 128;
        all.then(|| {
            *n = 0;
            now.wrapping_sub(core::mem::replace(was, now))
        })
    });
    if let Some(ms) = told {
        cx.m.note("pictures it drew: the last 128 took, ms: ", ms);
    }
    let due = desk(cx, |d| {
        d.still.looked = now;
        // (beside 3D it is seen only once something is drawn in it)
        let due = d.still.look(now, sum)
            || !d.still.owed && solid.is_none() && d.still.again(now, d.shown);
        if due {
            (d.shown, d.still.owed) = (now, false);
        }
        due
    });
    if due {
        show(cx);
    }
}

#[cfg(test)]
#[test]
fn a_moving_picture_is_shown_once_each_and_a_still_one_again() {
    // (a picture each 150 ms, asked every 5: Pocket Duke3D's pace)
    let (mut still, mut shown, mut times) = (Still::NEW, 0, 0);
    let mut go = |from: u32, to: u32, each: u32| {
        for now in (from..to).step_by(5) {
            let due = still.look(now, now / each + 1);
            if due || !still.owed && still.again(now, shown) {
                (shown, still.owed) = (now, false);
                times += 1;
            }
        }
        core::mem::take(&mut times)
    };
    assert_eq!(go(0, 90 * 10, 90), 10);
    // (nothing the few pixels tell: ten a second)
    assert!((8..=10).contains(&go(900, 1900, 10_000)));
}

/// A 3D frame goes to the glass: the screen's own memory, which a program may
/// have asked for as well, is not laid over it. Quake 3 asks and draws nothing
/// there: that empty picture went over its 3D ten times a second (X51v, run
/// rs11-q3: 16 frames a second where it had 27).
pub fn solid(cx: &Cx<'_>) {
    if !desk(cx, |d| d.straight) {
        return;
    }
    let now = super::user::now(cx);
    // (no pixel is read here: this is inside a 3D call, whose reads a recording
    // keeps and the PC makes again, and it has no such screen: Quake 3's
    // videos stood still from its first frame, X51v, 2026-12-30)
    desk(cx, |d| {
        d.still.begun |= d.still.solid.replace(now).is_none()
    });
}

/// A sum of a few of the screen's pixels, all over it.
fn few(cx: &Cx<'_>) -> u32 {
    const ACROSS: i32 = 20;
    const DOWN: i32 = 26;
    let s = gdi::screen(cx);
    let mut sum = 1u32;
    for k in 0..DOWN {
        let y = (2 * k + 1) * s.h / (2 * DOWN);
        for i in 0..ACROSS {
            // (each row's a little further on: no column goes unseen)
            let x = (i * s.w + k * 7 % ACROSS * s.w / ACROSS) / ACROSS;
            let mut p = [0u8; 2];
            cx.m.read(s.at + 2 * (y * s.w + x).cast_unsigned(), &mut p);
            sum = (sum.rotate_left(5) ^ u32::from(u16::from_le_bytes(p))).wrapping_mul(0x9E37_79B1);
        }
    }
    sum
}

fn properties(cx: &Cx<'_>) -> u64 {
    let s = gdi::screen(cx);
    let (w, h) = (s.w.cast_unsigned(), s.h.cast_unsigned());
    give(cx, &[w, h, 2, 2 * w, 16, COLORS])
}

/// The buttons: each its number and where on the screen it is nearest to.
/// Asked for a game held sideways (the pad at its left), up is the button
/// that is up then: a game that turns its own picture has its pad turned by
/// this answer alone.
fn keys(cx: &Cx<'_>) -> u64 {
    const LANDSCAPE: u32 = 3;
    let s = gdi::screen(cx);
    let (w, h) = (s.w, s.h);
    desk(cx, |d| d.upright = cx.n(1) != LANDSCAPE);
    let [up, down, left, right] = if cx.n(1) == LANDSCAPE {
        [0x25, 0x27, 0x28, 0x26]
    } else {
        [0x26, 0x28, 0x25, 0x27]
    };
    let places = [
        (up, w / 2, h),
        (down, w / 2, h),
        (left, w / 2, h),
        (right, w / 2, h),
        (0xC1, w / 8, h),
        (0xC2, 3 * w / 8, h),
        (0xC3, 5 * w / 8, h),
        (0x0D, w / 2, h),
    ];
    let words: Vec<u32> = places
        .iter()
        .flat_map(|&(k, x, y)| [k, x.cast_unsigned(), y.cast_unsigned()])
        .collect();
    give(cx, &words)
}

/// Where the screen's pixels are. Until a program says a frame is done it
/// may be one that never will ([`show_straight`]).
fn begin_draw(cx: &Cx<'_>) -> u64 {
    let s = gdi::screen(cx);
    // (its last picture may be on its way still)
    cx.m.down();
    desk(cx, |d| d.straight = !d.says_done);
    u64::from(s.at)
}

/// `ExtEscape`: a device context, which, bytes in, in, bytes out, out. Of the
/// display's own escapes the one Windows Mobile 5 put in GAPI's place
/// (`GETRAWFRAMEBUFFER`): the same picture a GAPI game draws in, and seen the
/// same way, for nothing says here when a frame is done ([`show_straight`]).
pub fn escape(cx: &Cx<'_>) -> u64 {
    const QUERY: u32 = 8;
    const RAW: u32 = 0x0002_0001;
    /// `FORMAT_565`, and 16 bits a pixel over it.
    const FORMAT: u32 = 16 << 16 | 1;
    match cx.n(1) {
        QUERY => u64::from(cx.n(3) != 0 && cx.word(cx.n(3)) == RAW),
        RAW if cx.n(4) >= 24 && cx.n(5) != 0 => {
            let (at, s) = (begin_draw(cx) as u32, gdi::screen(cx));
            let (w, h) = (s.w.cast_unsigned(), s.h.cast_unsigned());
            desk(cx, |d| d.upright = true);
            cx.put(cx.n(5), &[FORMAT, at, 2, 2 * w, w, h]);
            1
        }
        _ => 0,
    }
}

fn end_draw(cx: &Cx<'_>) -> u64 {
    desk(cx, |d| (d.straight, d.says_done) = (false, true));
    show(cx);
    1
}

library!(Dll::Gx, LIST, FUNS, 0, {
    "?GXOpenDisplay@@YAHPAUHWND__@@K@Z" => |c| { gdi::screen(c); 1 },
    "?GXCloseDisplay@@YAHXZ" => |c| { desk(c, |d| d.straight = false); 1 },
    "?GXBeginDraw@@YAPAXXZ" => begin_draw,
    "?GXEndDraw@@YAHXZ" => end_draw,
    "?GXGetDisplayProperties@@YA?AUGXDisplayProperties@@XZ" => properties,
    "?GXGetDefaultKeys@@YA?AUGXKeyList@@H@Z" => keys,
    "?GXOpenInput@@YAHXZ" => |_| 1,
    "?GXCloseInput@@YAHXZ" => |_| 1,
    // (a frame goes to the glass whole, whichever part it says it draws)
    "?GXSetViewport@@YAHKKKK@Z" => |_| 1,
    // (never in memory that moves: where a frame is stays for good)
    "?GXIsDisplayDRAMBuffer@@YAHXZ" => |_| 0,
    "?GXSuspend@@YAHXZ" => |_| 1,
    "?GXResume@@YAHXZ" => |_| 1,
});

/// The bars and the keyboard's key: a program here has the whole screen,
/// so there is nothing to put away.
pub mod shell {
    use super::super::{Cx, answers, library};

    /// `SHSipInfo`: which question, a word, where to.
    fn keyboard(cx: &Cx<'_>) -> u64 {
        const HOW_IT_IS: u32 = 225;
        if cx.n(0) == HOW_IT_IS {
            answers::no_keyboard(cx, cx.n(2))
        } else {
            0
        }
    }

    library!(rp_ce_api::Dll::Aygshell, LIST, FUNS, 0, {
        "SHFullScreen" => |_| 1,
        "SHSipPreference" => |_| 1,
        // (no bar and no keyboard to make room for)
        "SHHandleWMActivate" => |_| 1,
        "SHHandleWMSettingChange" => |_| 1,
        "SHDoneButton" => |_| 1,
        "SHInitExtraControls" => |_| 1,
        "SHSipInfo" => keyboard,
        "SHInitDialog" => super::super::dialog::whole_screen,
        // (no other program is open)
        "SHCloseApps" => |_| 1,
        // (`E_NOTIMPL`: a Pocket PC with no motor in it, as every Axim)
        "?Vibrate@@YAJKPBUVIBRATENOTE@@HK@Z" => |_| 0x8000_4001,
        "?VibrateStop@@YAJXZ" => |_| 0x8000_4001,
        "?VibrateGetDeviceCaps@@YAHW4VIBRATEDEVICECAPS@@@Z" => |_| 0,
        // (the person's own sounds stay as they are)
        "SndSetSound" => |_| 0x8000_4001,
    });
}

/// The common controls: a program may say it will use them.
pub mod controls {
    use super::super::library;

    library!(rp_ce_api::Dll::Commctrl, LIST, FUNS, 0, {
        "InitCommonControls" => |_| 0,
    });
}

/// Where a program is told its documents go: its own folder, since that is
/// all of the card it sees (ADR-0043 rule 8).
pub mod folder {
    use super::super::{Cx, Sys, library};

    fn documents(cx: &Cx<'_>) -> u64 {
        const MOST: u32 = 260;
        let to = cx.n(1);
        if to == 0 || cx.m.system(Sys::OwnPath, [0, to, MOST, 0]) == 0 {
            return 0;
        }
        let own = cx.wide(to);
        let end = own.iter().rposition(|&c| c == 0x5C).unwrap_or(0);
        cx.m.write(to + 2 * end as u32, &[0, 0]);
        1
    }

    /// `SHGetSpecialFolderPath`: a window, where to, which: its own folder,
    /// but for the two whose names an installer's paths begin with. A program
    /// that asks for `Program Files` and adds the folder it was installed in
    /// is found there wherever it was copied to (`View::installed`).
    fn special(cx: &Cx<'_>) -> u64 {
        const WINDOWS: u32 = 0x24;
        const PROGRAMS: u32 = 0x26;
        let to = cx.n(1);
        let name = match cx.n(2) & 0xFF {
            WINDOWS => r"\Windows",
            PROGRAMS => r"\Program Files",
            _ => return documents(cx),
        };
        if to == 0 {
            return 0;
        }
        let name: alloc::vec::Vec<u16> = name.encode_utf16().collect();
        cx.put_wide(to, 260, &name);
        1
    }

    /// The folders of the system by their number.
    pub mod known {
        use super::super::super::library;
        library!(rp_ce_api::Dll::Coredll, LIST, FUNS, 0, {
            "SHGetSpecialFolderPath" => super::special,
        });
    }

    library!(rp_ce_api::Dll::Ceshell, LIST, FUNS, 0, {
        "SHGetDocumentsFolder" => documents,
    });
}

#[cfg(test)]
mod tests {
    use super::super::Machine;
    use super::super::pretend::Pretend;
    use super::*;

    #[test]
    fn a_game_draws_a_frame_and_it_is_shown_whole() {
        let p = Pretend::new();
        let to = p.room(24);
        p.ask(Dll::Gx, "?GXOpenDisplay@@YAHPAUHWND__@@K@Z", &[0, 1]);
        let name = "?GXGetDisplayProperties@@YA?AUGXDisplayProperties@@XZ";
        assert_eq!(p.ask(Dll::Gx, name, &[to]), u64::from(to));
        let s = Cx::new(&p, 0).words::<6>(to);
        let (w, h) = p.screen();
        assert_eq!(s, [w as u32, h as u32, 2, 2 * w as u32, 16, COLORS]);
        p.shown.borrow_mut().clear();
        let at = p.ask(Dll::Gx, "?GXBeginDraw@@YAPAXXZ", &[]) as u32;
        p.write(at, &[0x34, 0x12]);
        p.ask(Dll::Gx, "?GXEndDraw@@YAHXZ", &[]);
        assert_eq!(*p.shown.borrow(), [Rect::new(0, 0, w, h)]);
        assert_eq!(p.word(gdi::screen(&Cx::new(&p, 0)).at) & 0xFFFF, 0x1234);
    }

    #[test]
    fn a_row_too_many_falls_on_nothing_of_the_game_s() {
        let p = Pretend::new();
        let before = p.room(64);
        let at = p.ask(Dll::Gx, "?GXBeginDraw@@YAPAXXZ", &[]) as u32;
        let (w, h) = p.screen();
        let (row, all) = (2 * w as u32, 2 * (w * h) as u32);
        let after = p.room(64);
        assert!(before + 64 + 4 * row <= at);
        assert!(at + all + 4 * row <= after);
    }

    #[test]
    fn a_game_that_never_says_done_is_seen_all_the_same() {
        let p = Pretend::new();
        let m = p.room(28);
        p.ask(Dll::Gx, "?GXOpenDisplay@@YAHPAUHWND__@@K@Z", &[0, 1]);
        p.shown.borrow_mut().clear();
        p.ask(Dll::Gx, "?GXBeginDraw@@YAPAXXZ", &[]);
        for _ in 0..5 {
            p.clock.set(p.clock.get() + 3);
            p.core("PeekMessageW", &[m, 0, 0, 0, 0]);
        }
        let (w, h) = p.screen();
        assert_eq!(*p.shown.borrow(), [Rect::new(0, 0, w, h)]);
        // once it says so, it is shown when it does and not between
        p.ask(Dll::Gx, "?GXEndDraw@@YAHXZ", &[]);
        p.ask(Dll::Gx, "?GXBeginDraw@@YAPAXXZ", &[]);
        p.shown.borrow_mut().clear();
        p.clock.set(p.clock.get() + 100);
        p.core("PeekMessageW", &[m, 0, 0, 0, 0]);
        assert!(p.shown.borrow().is_empty());
    }

    /// Dreamway halves its pictures straight into it, and asks nothing else.
    #[test]
    fn the_raw_screen_is_the_one_a_game_draws_in() {
        let p = Pretend::new();
        let (m, to, which) = (p.room(28), p.room(24), p.room(4));
        let raw = 0x0002_0001u32;
        for (q, known) in [(raw, 1), (8, 0)] {
            p.write(which, &q.to_le_bytes());
            assert_eq!(p.core("ExtEscape", &[1, 8, 4, which, 0, 0]), known);
        }
        assert_eq!(p.core("ExtEscape", &[1, raw, 0, 0, 20, to]), 0);
        assert_eq!(p.core("ExtEscape", &[1, raw, 0, 0, 24, to]), 1);
        let (w, h) = p.screen();
        let [format, at, x, y, across, down] = Cx::new(&p, 0).words::<6>(to);
        assert_eq!((format, x, y), (0x0010_0001, 2, 2 * w as u32));
        assert_eq!((across, down), (w as u32, h as u32));
        assert_eq!(at, gdi::screen(&Cx::new(&p, 0)).at);
        asked(&p, m, 200);
        p.write(at, &vec![7; (2 * w * h) as usize]);
        assert_eq!(asked(&p, m, 20), 1, "seen with no word said");
    }

    /// Asked each millisecond for `ms`: how often its picture was shown.
    fn asked(p: &Pretend, m: u32, ms: u32) -> usize {
        p.shown.borrow_mut().clear();
        for _ in 0..ms {
            p.clock.set(p.clock.get() + 1);
            p.core("PeekMessageW", &[m, 0, 0, 0, 0]);
        }
        p.shown.borrow().len()
    }

    /// Quake 3 asks for the screen's memory and draws in 3D alone.
    #[test]
    fn an_unused_picture_is_never_laid_over_a_3d_frame() {
        let p = Pretend::new();
        let m = p.room(28);
        p.ask(Dll::Gx, "?GXOpenDisplay@@YAHPAUHWND__@@K@Z", &[0, 1]);
        let at = p.ask(Dll::Gx, "?GXBeginDraw@@YAPAXXZ", &[]) as u32;
        assert!(asked(&p, m, 300) > 1);
        for _ in 0..20 {
            solid(&Cx::new(&p, 0));
            assert_eq!(asked(&p, m, 40), 0);
        }
        // a long wait between two frames: the 3D stays
        assert_eq!(asked(&p, m, 3000), 0);
        // but what it does draw there is seen
        let (w, h) = p.screen();
        p.write(at, &vec![9; (2 * w * h) as usize]);
        assert_eq!(asked(&p, m, 50), 1);
    }

    #[test]
    fn a_half_drawn_picture_is_not_seen_and_a_whole_one_is_at_once() {
        let p = Pretend::new();
        let m = p.room(28);
        p.ask(Dll::Gx, "?GXOpenDisplay@@YAHPAUHWND__@@K@Z", &[0, 1]);
        let at = p.ask(Dll::Gx, "?GXBeginDraw@@YAPAXXZ", &[]) as u32;
        let (w, h) = p.screen();
        let fill = |c: u8| p.write(at, &vec![c; (2 * w * h) as usize]);
        asked(&p, m, 200);
        for c in 1..6 {
            // the room, a look for messages, then the hands: only then seen
            fill(2 * c);
            assert_eq!(asked(&p, m, 3), 0);
            fill(2 * c + 1);
            assert_eq!(asked(&p, m, 20), 1);
        }
        // one that asks once a picture is seen each time it asks
        for c in 20..24 {
            fill(c);
            asked(&p, m, 1);
            p.clock.set(p.clock.get() + 30);
        }
        for c in 30..34 {
            fill(c);
            assert_eq!(asked(&p, m, 1), 1, "{c}");
            p.clock.set(p.clock.get() + 30);
        }
    }

    #[test]
    fn a_program_s_documents_are_in_its_own_folder() {
        let p = Pretend::new();
        let to = p.room(520);
        assert_eq!(p.ask(Dll::Ceshell, "SHGetDocumentsFolder", &[0, to]), 1);
        let s = Cx::new(&p, 0).wide(to);
        assert_eq!(String::from_utf16_lossy(&s), "\\Game");
    }

    /// Earthworm Jim opens `Program Files` and the folder it was installed in.
    #[test]
    fn program_files_is_itself_so_that_an_installed_path_is_found() {
        let p = Pretend::new();
        let to = p.room(520);
        let ask = |which| {
            assert_eq!(p.core("SHGetSpecialFolderPath", &[0, to, which, 0]), 1);
            String::from_utf16_lossy(&Cx::new(&p, 0).wide(to))
        };
        assert_eq!(
            [ask(0x26), ask(0x24), ask(5)],
            [r"\Program Files", r"\Windows", r"\Game"]
        );
        assert_eq!(p.core("SHGetSpecialFolderPath", &[0, 0, 0x26, 0]), 0);
    }

    #[test]
    fn the_buttons_have_the_numbers_their_messages_have() {
        let p = Pretend::new();
        let to = p.room(96);
        p.ask(Dll::Gx, "?GXGetDefaultKeys@@YA?AUGXKeyList@@H@Z", &[to, 2]);
        let vk: Vec<u32> = (0..8).map(|k| p.word(to + 12 * k)).collect();
        assert_eq!(vk, [0x26, 0x28, 0x25, 0x27, 0xC1, 0xC2, 0xC3, 0x0D]);
        // held sideways: its left edge is up, its foot is left
        p.ask(Dll::Gx, "?GXGetDefaultKeys@@YA?AUGXKeyList@@H@Z", &[to, 3]);
        let vk: Vec<u32> = (0..8).map(|k| p.word(to + 12 * k)).collect();
        assert_eq!(vk, [0x25, 0x27, 0x28, 0x26, 0xC1, 0xC2, 0xC3, 0x0D]);
    }
}
