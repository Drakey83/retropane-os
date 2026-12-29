//! What may be written to the built-in flash chip's registers: only what a
//! read needs (docs/hw/flash.md, R740). Dell's bootloader is in that chip,
//! and a card can't bring a device back without it.
//!
//! Rule 0. A driver that promises not to write (ours, or any) can be wrong
//! or be replaced; this is under every driver, at the one place a write can
//! leave by. The list is of what is let through, so whatever isn't known is
//! refused, and one refusal shuts the chip off until the next start.

/// The registers' writes, one by one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guard {
    shut: bool,
}

impl Guard {
    /// Nothing refused yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { shut: false }
    }

    /// Whether a write was refused since the start.
    #[must_use]
    pub const fn shut(&self) -> bool {
        self.shut
    }

    /// Whether `value` may be written at `offset` of the chip's window. The
    /// first that may not is the last that is asked.
    pub const fn lets(&mut self, offset: usize, value: u16) -> bool {
        let read = matches!(
            (offset, value),
            // which chip; the normal mode and its complement
            (0x100A, 0..=3) | (0x100C, 5) | (0x1072, 0xFA)
            // the register the next read is for; a page's end; no operation
            | (0x101A, _) | (0x101E | 0x103E, 0)
            // rest, page, the two reading modes, both planes' page
            | (0x1032, 0 | 0x0E | 9 | 5 | 0x12)
            // rest, from the start, mode, fast, page address, fetch, place, give
            | (0x1034, 0xFF | 0 | 0xA2 | 0x22 | 0x60 | 0x30 | 5 | 0xE0)
            // an address's byte; enabled; the error check, reading
            | (0x1036, 0..=0xFF) | (0x1038, 0x10) | (0x1040, 0x9A0F)
        );
        if !read {
            self.shut = true;
        }
        !self.shut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every register of the window with every value: what is let through is
    /// a handful, and none of it writes, erases, unlocks or moves an area.
    #[test]
    fn nothing_but_a_reads_writes_is_let_through() {
        for offset in 0..0x2000 {
            let n = (0..=u16::MAX)
                .filter(|v| Guard::new().lets(offset, *v))
                .count();
            let want = match offset {
                0x100A => 4,
                0x100C | 0x1072 | 0x101E | 0x103E | 0x1038 | 0x1040 => 1,
                0x101A => 0x1_0000,
                0x1032 => 5,
                0x1034 => 8,
                0x1036 => 0x100,
                _ => 0,
            };
            assert_eq!(n, want, "{offset:#x}");
        }
        // the flash commands every NAND of the kind writes and erases with
        for c in [0x80, 0x10, 0x11, 0x15, 0xD0, 0x71, 0x85] {
            assert!(!Guard::new().lets(0x1034, c), "{c:#x}");
        }
    }

    #[test]
    fn one_refusal_shuts_it() {
        let mut g = Guard::new();
        assert!(g.lets(0x1034, 0x60) && !g.shut());
        assert!(!g.lets(0x1034, 0xD0));
        assert!(g.shut() && !g.lets(0x1034, 0x60), "nor a read's after it");
    }
}
