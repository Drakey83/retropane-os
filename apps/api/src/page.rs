//! A scrolled page's surface (R787c): the list that scrolls it, the
//! targets drawn on it (in the page's content, so the D-pad reaches what is
//! scrolled away), the fixed ones over it (page dots, the three-dot key),
//! the D-pad's focus and the target under the pen, and the page's height.
//!
//! Iterate, don't imitate (rule 0): Windows Mobile's controls each kept
//! their own hit-testing and focus, and every app re-wrote the scroll
//! offset's arithmetic. RetroPane's apps drew their targets into one list
//! each, but the ring's pages and the Music app shared theirs through one
//! big struct, so neither could stand alone. This is that list made a
//! part of its own, generic over the app's target type, so any page (the
//! ring's, the Music app's, another app's) gets the same offsets, rings,
//! key states and cut panels from one place.

use crate::kit::{self, Focus, Hits, KeyState, TEXT};
use crate::scroll::List;
use crate::{Ctx, Frame, Rect};

/// A scrolled page's surface; `H` is the app's target, `N` how many it
/// keeps a page.
pub struct Surface<H: Copy + PartialEq, const N: usize> {
    /// The window the page scrolls in (screen rows).
    pub view: Rect,
    /// The scroll.
    pub list: List,
    /// Every target, in the page's content (row 0 is the window's top with
    /// the list at rest).
    pub spots: Hits<H, N>,
    /// The fixed targets over the page (screen rows).
    pub dots: Hits<H, 16>,
    /// The D-pad's focus.
    pub fsel: Option<H>,
    /// The target under the pen.
    pub down: Option<H>,
    /// The page's height (content px).
    pub tall: u16,
}

impl<H: Copy + PartialEq, const N: usize> Surface<H, N> {
    /// Nothing drawn yet, at rest, in window `view`.
    #[must_use]
    pub const fn new(view: Rect) -> Self {
        Self {
            view,
            list: List::new(),
            spots: Hits::new(),
            dots: Hits::new(),
            fsel: None,
            down: None,
            tall: 0,
        }
    }

    /// A content rect on the screen now (the list's offset applied), if
    /// any part of it is on the screen's rows.
    #[must_use]
    pub fn screen(&self, r: Rect) -> Option<Rect> {
        let y = i32::from(self.view.y) + i32::from(r.y) - self.list.offset();
        let (top, bottom) = (y.max(0), y + i32::from(r.h));
        // Cut by the screen's top and all behind the page's own header: not
        // drawn. Its last rows were handed on as if whole, and what a key
        // or a panel lays out inside itself had less than no room there
        // (Radio's page, found by the words check scrolling it, R1191).
        if y < 0 && bottom <= i32::from(self.view.y) {
            return None;
        }
        (bottom > top && top < 640).then(|| Rect::new(r.x, top as u16, r.w, (bottom - top) as u16))
    }

    /// The screen point `(x, y)` in the page's content.
    #[must_use]
    pub fn content(&self, x: u16, y: u16) -> Option<(u16, u16)> {
        // (R884: a tap within the slop above the window, under the band,
        // is its top row's, kit::TAP_SLOP; under the window lie its keys,
        // the more-below cue's among them, so nothing is widened there)
        let v = self.view;
        if x < v.x || x >= v.x + v.w || y + crate::kit::TAP_SLOP < v.y || y >= v.y + v.h {
            return None;
        }
        let y = y.max(v.y);
        let cy = i32::from(y) - i32::from(self.view.y) + self.list.offset();
        u16::try_from(cy).ok().map(|cy| (x, cy))
    }

    /// Where target `h` is on the screen now (a fixed one first), inside
    /// the window.
    #[must_use]
    pub fn spot(&self, h: H) -> Option<Rect> {
        if let Some(r) = self.dots.find(h) {
            return Some(r);
        }
        let r = self.screen(self.spots.find(h)?)?;
        let v = r.intersect(&self.view);
        (!v.is_empty()).then_some(v)
    }

    /// A target at content rect `r`: kept for the pen and the D-pad.
    pub fn spot_at(&mut self, r: Rect, h: H) {
        self.spots.add(r, h);
    }

    /// The key state of target `h`: pressed under the pen, glowing when
    /// focused.
    #[must_use]
    pub fn state(&self, h: H) -> KeyState {
        if self.down == Some(h) {
            KeyState::Down
        } else if self.fsel == Some(h) {
            KeyState::On
        } else {
            KeyState::Rest
        }
    }

    /// The D-pad's ring, where its target is on the screen.
    pub fn focus_ring(&self, f: &mut Frame) {
        if let Some(r) = self.fsel.and_then(|h| self.spot(h)) {
            let mut fc = Focus::default();
            fc.set(r);
            fc.ring(f, core::iter::once(r));
        }
    }

    /// The D-pad's focus moved by arrow `k` to the nearest target that
    /// way (the list scrolled to it): `false` when there is none.
    pub fn step_focus(&mut self, k: crate::Key) -> bool {
        let mut f = Focus::default();
        if let Some(r) = self.fsel.and_then(|h| self.spots.find(h)) {
            f.set(r);
        }
        self.step_with(f, k)
    }

    /// [`Self::step_focus`] as from content rect `r` (the focus coming back
    /// into the page from what stands round it).
    pub fn step_from(&mut self, k: crate::Key, r: Rect) -> bool {
        let mut f = Focus::default();
        f.set(r);
        self.step_with(f, k)
    }

    fn step_with(&mut self, mut f: Focus, k: crate::Key) -> bool {
        if f.step(k, self.spots.rects()) {
            let r = f.rect().unwrap_or(self.view);
            self.fsel = self.spots.at(r.x + r.w / 2, r.y + r.h / 2);
            self.list
                .show(i32::from(r.y), i32::from(r.h), i32::from(self.view.h));
            return true;
        }
        false
    }

    /// A panel at content rect `r`, cut at the screen's top.
    pub fn panel(&self, f: &mut Frame, cx: &Ctx, r: Rect) {
        if self.screen(r).is_some() {
            // (its cut told to the renderer: the same panel however much of
            // it is past the screen's top, so a drag draws no row again)
            let y = i32::from(self.view.y) + i32::from(r.y) - self.list.offset();
            let _ = kit::panel_at(f, cx, r.x, y, r.w, r.h);
        }
    }

    /// A key with a word at content rect `r`, its target `h`.
    pub fn word_key(&mut self, f: &mut Frame, cx: &Ctx, r: Rect, word: &[u8], h: H) {
        self.spot_at(r, h);
        if let Some(s) = self.screen(r) {
            kit::key(f, cx, s, self.state(h));
            if s.h == r.h {
                kit::centred(f, s, s.y + s.h / 2 + 6, cx.fonts.label, TEXT, word);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Rect = Rect::new(0, 100, 480, 400);

    /// A content rect maps to the screen through the scroll, cut at the
    /// screen's top; the point maps back.
    #[test]
    fn content_and_screen_agree() {
        let s: Surface<u8, 4> = Surface::new(VIEW);
        assert_eq!(
            s.screen(Rect::new(10, 20, 50, 30)),
            Some(Rect::new(10, 120, 50, 30))
        );
        assert_eq!(s.content(10, 130), Some((10, 30)));
        assert_eq!(s.content(10, 50), None);
    }

    /// R1191: what is cut by the screen's top is there while any of it is
    /// past the header, and never as a last few rows behind it.
    #[test]
    fn a_piece_cut_behind_the_header_is_not_drawn() {
        let mut up: Surface<u8, 4> = Surface::new(VIEW);
        up.list.fit(1_000, VIEW.h);
        up.list.scroll.set(130);
        // -30..10, all behind the header's 100 rows
        assert_eq!(up.screen(Rect::new(0, 0, 40, 40)), None);
        // whole behind it: as before
        assert!(up.screen(Rect::new(0, 40, 40, 40)).is_some());
        // a tall panel cut at the top and seen under the header
        assert_eq!(
            up.screen(Rect::new(0, 0, 40, 200)),
            Some(Rect::new(0, 0, 40, 170))
        );
    }

    /// A target is found where it was drawn, the fixed ones first; the
    /// pen's and the D-pad's states read back.
    #[test]
    fn spots_states_and_fixed_targets() {
        let mut s: Surface<u8, 4> = Surface::new(VIEW);
        s.spot_at(Rect::new(0, 0, 40, 40), 1);
        s.dots.add(Rect::new(400, 20, 40, 40), 2);
        assert_eq!(s.spot(1), Some(Rect::new(0, 100, 40, 40)));
        assert_eq!(s.spot(2), Some(Rect::new(400, 20, 40, 40)));
        assert_eq!(s.spot(3), None);
        s.fsel = Some(1);
        s.down = Some(2);
        assert_eq!(s.state(1), KeyState::On);
        assert_eq!(s.state(2), KeyState::Down);
        assert_eq!(s.state(3), KeyState::Rest);
    }
}
