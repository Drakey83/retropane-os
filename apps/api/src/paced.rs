//! A motion the program paces itself: what its last frame was of it.
//!
//! The Music app's lyrics roll a pixel when a pixel is due, 10 to 20 times
//! a second (R1064), so no count of frames a second can grade them. Iterate
//! (rule 0): the program first kept its own counts and wrote its own log
//! line, and so had to guess why its page had not been drawn, and its last
//! steps went unsaid when the OS was left. Now the program says of each
//! frame only what it alone knows, how late the pixel came; the image,
//! which knows what was on the screen and writes the log's end, judges.

/// The frame last drawn, of a motion the program paces itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paced {
    /// The slow roll's and nothing else's: it joins no movement graded in
    /// frames a second.
    pub alone: bool,
    /// Part of a glide begun by a seek: a movement like any other.
    pub glides: bool,
    /// The roll moved by a pixel or more.
    pub step: Option<Step>,
}

/// One step of a slow roll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// How long after its (first) pixel was due it was drawn (ms).
    pub late: u32,
    /// It was of two pixels or more.
    pub jump: bool,
    /// The song was paused.
    pub held: bool,
}

/// The most a step's lateness is told as: half an hour and more.
const MOST: u32 = (1 << 27) - 1;

impl Paced {
    /// Nothing of the kind.
    pub const NONE: Self = Self {
        alone: false,
        glides: false,
        step: None,
    };

    /// As it crosses from the program.
    #[must_use]
    pub fn bits(self) -> u32 {
        let step = self.step.map_or(0, |s| {
            1 << 2 | u32::from(s.jump) << 3 | u32::from(s.held) << 4 | s.late.min(MOST) << 5
        });
        u32::from(self.alone) | u32::from(self.glides) << 1 | step
    }

    /// [`Self::bits`] back: every word is one, so none is refused.
    #[must_use]
    pub const fn of(b: u32) -> Self {
        Self {
            alone: b & 1 != 0,
            glides: b & 2 != 0,
            step: if b & 4 != 0 {
                Some(Step {
                    late: b >> 5,
                    jump: b & 8 != 0,
                    held: b & 16 != 0,
                })
            } else {
                None
            },
        }
    }
}

#[cfg(test)]
#[test]
fn what_a_frame_was_crosses_whole() {
    for alone in [false, true] {
        for glides in [false, true] {
            for step in [None, Some((0, false, true)), Some((MOST, true, false))] {
                let step = step.map(|(late, jump, held)| Step { late, jump, held });
                let p = Paced {
                    alone,
                    glides,
                    step,
                };
                assert_eq!(Paced::of(p.bits()), p);
            }
        }
    }
}
