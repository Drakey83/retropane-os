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

/// 5, 6 and 5 bits a color, in memory that can be read (`kfDirect565`).
const COLORS: u32 = 0x80;

/// What a structure given back is written to: the call's first word, a
/// place the compiler added before what the program gave.
fn give(cx: &Cx<'_>, words: &[u32]) -> u64 {
    cx.put(cx.n(0), words);
    u64::from(cx.n(0))
}

fn properties(cx: &Cx<'_>) -> u64 {
    let s = gdi::screen(cx);
    let (w, h) = (s.w.cast_unsigned(), s.h.cast_unsigned());
    give(cx, &[w, h, 2, 2 * w, 16, COLORS])
}

/// The buttons: each its number and where on the screen it is nearest to.
fn keys(cx: &Cx<'_>) -> u64 {
    let s = gdi::screen(cx);
    let (w, h) = (s.w, s.h);
    let places = [
        (0x26, w / 2, h),
        (0x28, w / 2, h),
        (0x25, w / 2, h),
        (0x27, w / 2, h),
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

fn end_draw(cx: &Cx<'_>) -> u64 {
    let s = gdi::screen(cx);
    desk(cx, |d| d.touch(crate::windows::Rect::new(0, 0, s.w, s.h)));
    gdi::show(cx);
    1
}

library!(Dll::Gx, LIST, FUNS, 0, {
    "?GXOpenDisplay@@YAHPAUHWND__@@K@Z" => |c| { gdi::screen(c); 1 },
    "?GXCloseDisplay@@YAHXZ" => |_| 1,
    "?GXBeginDraw@@YAPAXXZ" => |c| u64::from(gdi::screen(c).at),
    "?GXEndDraw@@YAHXZ" => end_draw,
    "?GXGetDisplayProperties@@YA?AUGXDisplayProperties@@XZ" => properties,
    "?GXGetDefaultKeys@@YA?AUGXKeyList@@H@Z" => keys,
    "?GXOpenInput@@YAHXZ" => |_| 1,
    "?GXCloseInput@@YAHXZ" => |_| 1,
    "?GXSuspend@@YAHXZ" => |_| 1,
    "?GXResume@@YAHXZ" => |_| 1,
});

/// The bars and the keyboard's key: a program here has the whole screen,
/// so there is nothing to put away.
pub mod shell {
    use super::super::library;

    library!(rp_ce_api::Dll::Aygshell, LIST, FUNS, 0, {
        "SHFullScreen" => |_| 1,
        "SHSipPreference" => |_| 1,
        // (no other program is open)
        "SHCloseApps" => |_| 1,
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

    library!(rp_ce_api::Dll::Ceshell, LIST, FUNS, 0, {
        "SHGetDocumentsFolder" => documents,
    });
}

#[cfg(test)]
mod tests {
    use super::super::Machine;
    use super::super::pretend::Pretend;
    use super::*;
    use crate::windows::Rect;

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
    fn a_program_s_documents_are_in_its_own_folder() {
        let p = Pretend::new();
        let to = p.room(520);
        assert_eq!(p.ask(Dll::Ceshell, "SHGetDocumentsFolder", &[0, to]), 1);
        let s = Cx::new(&p, 0).wide(to);
        assert_eq!(String::from_utf16_lossy(&s), "\\Game");
    }

    #[test]
    fn the_buttons_have_the_numbers_their_messages_have() {
        let p = Pretend::new();
        let to = p.room(96);
        p.ask(Dll::Gx, "?GXGetDefaultKeys@@YA?AUGXKeyList@@H@Z", &[to, 2]);
        let vk: Vec<u32> = (0..8).map(|k| p.word(to + 12 * k)).collect();
        assert_eq!(vk, [0x26, 0x28, 0x25, 0x27, 0xC1, 0xC2, 0xC3, 0x0D]);
    }
}
