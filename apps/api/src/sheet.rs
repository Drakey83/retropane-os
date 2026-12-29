//! What an app drew, as bytes the shell checks (O5 P3's second half,
//! docs/design/app-processes.md): the app draws into a frame of its own,
//! [`Sheet::note`] writes its commands down, and [`Sheet::draw_on`] puts
//! them on the shell's frame. A frame holds addresses (a font, a glass
//! panel's art) the renderer follows with the OS's rights, so one taken as
//! it lies would lend an app those rights; here a font is one of the
//! shell's six by number and a panel one of the look's, and a command that
//! is neither is no command.
//!
//! Rule 0: Windows CE let every program draw straight on the screen's
//! memory and walk the window manager's lists; X11 and Android send every
//! picture's pixels or a display list through a server that unpacks it.
//! Ours sends only the list, about 14 bytes a command, and never a pixel:
//! pictures stay where they are and go by their handles. All in safe code.

use crate::{Argb, Cmd, Font, Fonts, Frame, LayerOp, Look, PanelArt, Pic, Rect};

/// A full frame's commands at their longest (a layer's show, 21 bytes),
/// every text, and the ends.
const ROOM: usize = rp_draw::MAX_CMDS * 24 + rp_draw::MAX_TEXT;

/// The commands of one drawing.
pub struct Sheet {
    b: [u8; ROOM],
    n: usize,
    at: usize,
    /// More was drawn than fits (not 0; a number, as an app can leave any
    /// byte here)
    over: u32,
}

/// What an app may draw with: what its call lends it.
#[derive(Clone, Copy)]
pub struct With<'a> {
    /// The fonts.
    pub fonts: &'a Fonts,
    /// The look, its glass.
    pub look: &'a Look,
}

impl With<'_> {
    fn fonts(&self) -> [&'static Font; 6] {
        let f = self.fonts;
        [f.ui, f.label, f.big, f.num, f.title, &crate::ticks::TICKS]
    }

    fn arts(&self) -> [&'static PanelArt; 6] {
        let l = self.look;
        [l.panel, l.pressed, l.key, l.key_down, l.on, l.blank]
    }
}

/// A number none of the lists has.
const NONE: u8 = u8::MAX;

/// A part of a command.
trait Part: Sized {
    fn put(&self, s: &mut Sheet, w: &With<'_>);
    fn take(s: &mut Sheet, w: &With<'_>) -> Option<Self>;
}

macro_rules! numbers {
    ($($t:ty),*) => { $(
        impl Part for $t {
            fn put(&self, s: &mut Sheet, _: &With<'_>) {
                s.push(&self.to_le_bytes());
            }
            fn take(s: &mut Sheet, _: &With<'_>) -> Option<Self> {
                s.next().map(<$t>::from_le_bytes)
            }
        }
    )* };
}
numbers!(u8, u16, i16, i32, Argb);

impl Part for bool {
    fn put(&self, s: &mut Sheet, w: &With<'_>) {
        u8::from(*self).put(s, w);
    }
    fn take(s: &mut Sheet, w: &With<'_>) -> Option<Self> {
        match u8::take(s, w)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl Part for Rect {
    fn put(&self, s: &mut Sheet, _: &With<'_>) {
        let ([a, b], [c, d]) = (self.x.to_le_bytes(), self.y.to_le_bytes());
        let ([e, f], [g, h]) = (self.w.to_le_bytes(), self.h.to_le_bytes());
        s.push(&[a, b, c, d, e, f, g, h]);
    }
    /// A rectangle whose far edge has no number is none: the renderer adds
    /// them.
    fn take(s: &mut Sheet, _: &With<'_>) -> Option<Self> {
        let [a, b, c, d, e, f, g, h] = s.next()?;
        let (x, y) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        let (rw, rh) = (u16::from_le_bytes([e, f]), u16::from_le_bytes([g, h]));
        (x.checked_add(rw).is_some() && y.checked_add(rh).is_some())
            .then_some(Rect::new(x, y, rw, rh))
    }
}

impl Part for Pic {
    fn put(&self, s: &mut Sheet, _: &With<'_>) {
        s.push(&self.record());
    }
    /// (Any handle: one that names no picture draws nothing.)
    fn take(s: &mut Sheet, _: &With<'_>) -> Option<Self> {
        s.next().map(Self::of_record)
    }
}

impl Part for &'static Font {
    fn put(&self, s: &mut Sheet, w: &With<'_>) {
        let same = |f: Option<&'static Font>| f.is_some_and(|f| core::ptr::eq(f, *self));
        let of = w.fonts().iter().zip(0u8..).find_map(|(f, k)| {
            (same(Some(f)).then_some(k)).or_else(|| same(f.glow).then_some(k | 0x80))
        });
        of.unwrap_or(NONE).put(s, w);
    }
    fn take(s: &mut Sheet, w: &With<'_>) -> Option<Self> {
        let k = u8::take(s, w)?;
        let f = *w.fonts().get(usize::from(k & 0x7F))?;
        if k & 0x80 == 0 { Some(f) } else { f.glow }
    }
}

impl Part for &'static PanelArt {
    fn put(&self, s: &mut Sheet, w: &With<'_>) {
        let k = w.arts().iter().position(|a| core::ptr::eq(*a, *self));
        k.map_or(NONE, |k| k as u8).put(s, w);
    }
    fn take(s: &mut Sheet, w: &With<'_>) -> Option<Self> {
        w.arts().get(usize::from(u8::take(s, w)?)).copied()
    }
}

/// An enum's cases by number (a new case with none doesn't build).
macro_rules! cases {
    ($t:ident { $( $n:literal $v:ident $({ $($f:ident),* })? ),* $(,)? } $( $rest:pat => $never:expr )?) => {
        impl Part for $t {
            #[cfg_attr(target_os = "none", optimize(speed))]
            fn put(&self, s: &mut Sheet, w: &With<'_>) {
                match self {
                    $( $t::$v $({ $($f),* })? => {
                        s.push(&[$n]);
                        $( $( $f.put(s, w); )* )?
                    } )*
                    $( $rest => $never(s), )?
                }
            }
            #[cfg_attr(target_os = "none", optimize(speed))]
            fn take(s: &mut Sheet, w: &With<'_>) -> Option<Self> {
                Some(match u8::take(s, w)? {
                    $( $n => {
                        $( $( let $f = Part::take(s, w)?; )* )?
                        $t::$v $({ $($f),* })?
                    } )*
                    _ => return None,
                })
            }
        }
    };
}

cases!(LayerOp {
    0 Capture { part, of },
    1 Show { card, from, arriving_in_card, band },
    2 Land,
    3 Depth { p, back },
});

/// A run of text's number: its bytes follow ([`Sheet::note`]).
const TEXT: u8 = 0;

// (an image of an app's own is refused: its pixels would be read with the
// OS's rights where the app says. A picture goes in the store. Every app's
// own tests draw through here, `guard::draw_through`: Music's looking glass
// was one, and closed it on the X51v at its tabs, 2026-12-16)
cases!(Cmd {
    1 Fill { r, color },
    2 HGradient { r, left, right },
    3 Tint { r, color },
    4 Outline { r, color },
    5 Pic { x, y, pic },
    6 Cover { x, y, pic, color },
    7 Pic16 { x, y, pic },
    8 Layers { op },
    9 Clip { r },
    10 Moving { r, offset },
    11 Panel { r, art, cut, left },
    12 Fade { r, dim, up },
} Cmd::Image { .. } | Cmd::Text { .. } => |s: &mut Sheet| s.push(&[NONE]));

impl Sheet {
    /// Nothing drawn, made where it lies.
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(
            slot,
            Sheet {
                b: [0; ROOM],
                n: 0,
                at: 0,
                over: 0,
            }
        )
    }

    /// Nothing drawn, and no byte of what was.
    pub fn wipe(&mut self) {
        self.b.fill(0);
        self.clear();
    }

    /// Nothing drawn (its old bytes past the end, never read).
    pub fn clear(&mut self) {
        (self.n, self.at, self.over) = (0, 0, 0);
    }

    #[inline]
    fn push(&mut self, b: &[u8]) {
        match self.b.get_mut(self.n..self.n + b.len()) {
            Some(to) => {
                to.copy_from_slice(b);
                self.n += b.len();
            }
            None => self.over = 1,
        }
    }

    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        if end > self.n {
            return None;
        }
        let b = self.b.get(self.at..end)?;
        self.at = end;
        Some(b)
    }

    fn next<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    /// `f`'s commands from the `from`th on, written down (the app's side).
    #[cfg_attr(target_os = "none", optimize(speed))]
    pub fn note(&mut self, f: &Frame, from: usize, w: &With<'_>) {
        self.clear();
        for c in f.cmds().skip(from) {
            if let Cmd::Text {
                x,
                baseline,
                font,
                color,
                text,
            } = c
            {
                let t = f.text_of(*text);
                self.push(&[TEXT]);
                x.put(self, w);
                baseline.put(self, w);
                font.put(self, w);
                color.put(self, w);
                (t.len() as u16).put(self, w);
                self.push(t);
            } else {
                c.put(self, w);
            }
        }
        self.over |= u32::from(f.overflowed());
    }

    /// Where [`Self::draw_on`] stopped at what isn't a command, and its
    /// number there.
    #[must_use]
    pub fn stopped(&self) -> (usize, u8) {
        (self.at, self.b.get(self.at).copied().unwrap_or(NONE))
    }

    /// The commands put on `f` (the shell's side); `false` when one isn't a
    /// command: `f` then holds those before it.
    #[cfg_attr(target_os = "none", optimize(speed))]
    #[must_use]
    pub fn draw_on(&mut self, f: &mut Frame, w: &With<'_>) -> bool {
        self.at = 0;
        // (what it was given to draw in: its own clips cut that further)
        let area = f.clip_now();
        let end = self.n.min(ROOM);
        self.n = end;
        while self.at < end {
            let start = self.at;
            if self.b.get(self.at) == Some(&TEXT) {
                self.at += 1;
                if self.text_on(f, w).is_none() {
                    self.at = start;
                    return false;
                }
            } else {
                let Some(c) = Cmd::take(self, w) else {
                    self.at = start;
                    return false;
                };
                f.push(match c {
                    Cmd::Clip { r } => Cmd::Clip {
                        r: r.intersect(&area),
                    },
                    Cmd::Moving { r, offset } => Cmd::Moving {
                        r: r.intersect(&area),
                        offset,
                    },
                    c => c,
                });
            }
        }
        if self.over != 0 {
            f.overflow();
        }
        true
    }

    #[cfg_attr(target_os = "none", optimize(speed))]
    fn text_on(&mut self, f: &mut Frame, w: &With<'_>) -> Option<()> {
        let (x, baseline) = (Part::take(self, w)?, Part::take(self, w)?);
        let (font, color) = (Part::take(self, w)?, Part::take(self, w)?);
        let n = u16::take(self, w)?;
        f.text(x, baseline, font, color, self.bytes(usize::from(n))?);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;

    static GLOW: Font = font(None);
    static ONE: Font = font(Some(&GLOW));
    static TWO: Font = font(None);
    static NO_ONES: Font = font(None);
    const fn font(glow: Option<&'static Font>) -> Font {
        Font {
            line: 20,
            ascent: 15,
            first: b' ',
            glyphs: &[],
            glow,
            glows: false,
            more: None,
        }
    }
    static DOT: rp_draw::Image = rp_draw::Image {
        w: 1,
        h: 1,
        px: &[0xFF00_0000],
    };
    static ART: PanelArt = art();
    static KEY: PanelArt = art();
    static NO_ART: PanelArt = art();
    const fn art() -> PanelArt {
        PanelArt {
            radius: 1,
            rows: &[0; 64],
            top: [0; 2],
            bottom: [0; 2],
            side: 0,
            corners: [&DOT; 4],
            frost: false,
            xf: rp_draw::Xf::NONE,
        }
    }
    const FONTS: Fonts = Fonts {
        ui: &ONE,
        label: &TWO,
        big: &TWO,
        num: &TWO,
        title: &TWO,
    };
    const LOOK: Look = Look {
        light: false,
        panel: &ART,
        pressed: &ART,
        key: &KEY,
        key_down: &ART,
        on: &ART,
        blank: &ART,
    };
    const WITH: With<'static> = With {
        fonts: &FONTS,
        look: &LOOK,
    };

    fn frame() -> &'static mut Frame {
        Frame::new_in(Box::leak(Box::new_uninit()))
    }
    fn sheet() -> &'static mut Sheet {
        Sheet::new_in(Box::leak(Box::new_uninit()))
    }
    const R: Rect = Rect::new(3, 40, 100, 20);
    const PIC: Pic = Pic::of_record([7, 0, 1, 2, 30, 0, 40, 0]);

    /// One of each command an app draws.
    fn each() -> [Cmd; 17] {
        let (color, pic, x, y) = (0x8012_3456, PIC, 5, 6);
        let show = LayerOp::Show {
            card: R,
            from: R,
            arriving_in_card: true,
            band: 12,
        };
        [
            Cmd::Fill { r: R, color },
            Cmd::HGradient {
                r: R,
                left: 1,
                right: u32::MAX,
            },
            Cmd::Tint { r: R, color },
            Cmd::Outline { r: R, color },
            Cmd::Fade {
                r: R,
                dim: 0x5800_0000,
                up: true,
            },
            Cmd::Pic { x, y, pic },
            Cmd::Cover { x, y, pic, color },
            Cmd::Pic16 { x, y, pic },
            Cmd::Layers {
                op: LayerOp::Capture { part: 1, of: 3 },
            },
            Cmd::Layers { op: show },
            Cmd::Layers { op: LayerOp::Land },
            Cmd::Layers {
                op: LayerOp::Depth { p: 9, back: true },
            },
            Cmd::Clip { r: R },
            Cmd::Moving { r: R, offset: -70 },
            Cmd::Panel {
                r: R,
                art: &ART,
                cut: 1,
                left: 2,
            },
            Cmd::Panel {
                r: R,
                art: &KEY,
                cut: 0,
                left: 0,
            },
            Cmd::Fill { r: R, color: 0 },
        ]
    }

    fn same(a: &Frame, b: &Frame) {
        let said = |f: &Frame| {
            f.cmds()
                .map(|c| match c {
                    Cmd::Text { text, .. } => std::format!("{c:?} {:?}", f.text_of(*text)),
                    c => std::format!("{c:?}"),
                })
                .collect::<std::vec::Vec<_>>()
        };
        assert_eq!(said(a), said(b));
    }

    #[test]
    fn every_command_comes_back_as_it_was_drawn() {
        let (app, shell, s) = (frame(), frame(), sheet());
        for c in each() {
            app.push(c);
        }
        app.clip(None);
        app.text(9, 30, &ONE, 0xFFFF_FFFF, b"Today");
        app.text(9, 60, &GLOW, 0xFFFF_FFFF, b"glowing");
        app.text(9, 90, &TWO, 1, b"");
        s.note(app, 0, &WITH);
        assert!(s.draw_on(shell, &WITH));
        same(app, shell);
        // fonts and panels are the shell's own, not copies
        assert!(
            shell
                .cmds()
                .any(|c| matches!(c, Cmd::Text { font, .. } if core::ptr::eq(*font, &GLOW)))
        );
        assert!(
            shell
                .cmds()
                .any(|c| matches!(c, Cmd::Panel { art, .. } if core::ptr::eq(*art, &KEY)))
        );
        assert!(!shell.overflowed());
    }

    #[test]
    fn what_isn_t_the_shell_s_is_refused() {
        let refused = |draw: &dyn Fn(&mut Frame)| {
            let (app, s) = (frame(), sheet());
            draw(app);
            s.note(app, 0, &WITH);
            !s.draw_on(frame(), &WITH)
        };
        assert!(refused(&|f| f.text(9, 30, &NO_ONES, 1, b"x")));
        assert!(refused(&|f| f.push(Cmd::Panel {
            r: R,
            art: &NO_ART,
            cut: 0,
            left: 0,
        })));
        assert!(refused(&|f| f.push(Cmd::Image {
            x: 0,
            y: 0,
            img: &DOT,
        })));
        // a rectangle past the numbers' end
        assert!(refused(&|f| f.push(Cmd::Fill {
            r: Rect {
                x: 1,
                y: 0,
                w: u16::MAX,
                h: 1,
            },
            color: 1,
        })));
    }

    /// Whatever bytes an app leaves, the shell reads on or refuses: no
    /// panic, nothing past the end, never a font or panel of its choosing.
    #[test]
    fn any_bytes_at_all_are_safe() {
        let (app, s) = (frame(), sheet());
        for c in each() {
            app.push(c);
        }
        app.text(9, 30, &ONE, 1, b"cut short");
        s.note(app, 0, &WITH);
        let (whole, n) = (s.b, s.n);
        for end in 0..n {
            (s.n, s.over) = (end, 0);
            let _ = s.draw_on(frame(), &WITH);
        }
        let mut seed = 12_345u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        let f = frame();
        for k in 0..20_000 {
            s.b = whole;
            for _ in 0..=k % 4 {
                s.b[next() as usize % n] = next() as u8;
            }
            s.n = if k % 50 == 0 { usize::MAX } else { n };
            s.over = next();
            f.clear();
            let _ = s.draw_on(f, &WITH);
            for c in f.cmds() {
                if let Cmd::Panel { art, .. } = c {
                    assert!(core::ptr::eq(*art, &ART) || core::ptr::eq(*art, &KEY));
                }
            }
        }
    }

    /// An app draws in the area it was given, whatever clip it asks for:
    /// the bars round it are the shell's.
    #[test]
    fn an_app_s_clip_never_leaves_its_area() {
        let (app, shell, s) = (frame(), frame(), sheet());
        let area = Rect::new(0, 50, 480, 500);
        shell.clip(Some(area));
        app.clip(None);
        app.push(Cmd::Moving {
            r: Rect::new(0, 0, 480, 640),
            offset: 3,
        });
        s.note(app, 0, &WITH);
        assert!(s.draw_on(shell, &WITH));
        for c in shell.cmds() {
            if let Cmd::Clip { r } | Cmd::Moving { r, .. } = c {
                assert_eq!(*r, area);
            }
        }
    }

    #[test]
    fn more_than_fits_is_said() {
        let (app, shell, s) = (frame(), frame(), sheet());
        for _ in 0..=rp_draw::MAX_CMDS {
            app.push(Cmd::Fill { r: R, color: 1 });
        }
        s.note(app, 0, &WITH);
        assert!(s.draw_on(shell, &WITH));
        assert!(shell.overflowed());
    }
}
