//! Calls made by jumping to a reserved address.
//!
//! Windows CE's own `coredll` enters the system by jumping to an address
//! that can't be run; the fault's address says which function is wanted.
//! Programs are meant to call `coredll` instead, and ADR-0010 expected none
//! to do it themselves. **Every one built with Microsoft's tools does, once:**
//! the C start-up code linked into it ends the process that way (seen in 39
//! modules of the 15 titles scanned, docs/research/legacy-layer.md 2).
//!
//! Rule 0. Windows CE takes a fault, a table walk and a process switch for
//! each such call. Ours don't reach the kernel: `coredll` is plain code
//! beside the program. The one trap call left is an exit, so it earns no
//! fast path; the program's fault reaches our library ([`Trap::at`] reads
//! it), which does the work of the named function.

/// Where the numbering starts, counting down.
const FIRST: u32 = 0xF001_0000;
/// The lowest address one can have.
const LAST: u32 = 0xF000_0000;

/// `GetCurrentThread()`'s value (`SYS_HANDLE_BASE + SH_CURTHREAD` in the
/// published headers, built into programs).
pub const CURRENT_THREAD: u32 = 65;
/// `GetCurrentProcess()`'s value.
pub const CURRENT_PROCESS: u32 = 66;

/// A function by its set and its place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trap {
    /// The set: 0 the kernel's, 1 threads', 2 processes'...
    pub set: u8,
    /// The function's place in the set.
    pub method: u8,
}

impl Trap {
    /// Ends the process whose handle is the first argument, with the second
    /// as its exit code.
    pub const TERMINATE_PROCESS: Self = Self { set: 2, method: 2 };

    /// The call a jump to `pc` makes; `None`: not such an address, so the
    /// fault is a real one.
    #[must_use]
    pub const fn at(pc: u32) -> Option<Self> {
        if pc < LAST || pc > FIRST || !pc.is_multiple_of(4) {
            return None;
        }
        let n = (FIRST - pc) / 4;
        Some(Self {
            set: (n >> 8) as u8,
            method: n as u8,
        })
    }

    /// Whether a jump to `pc` with `r0` ends the program itself.
    #[must_use]
    pub const fn is_exit(pc: u32, r0: u32) -> bool {
        r0 == CURRENT_PROCESS && matches!(Self::at(pc), Some(Self { set: 2, method: 2 }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exit_every_program_makes_is_known() {
        assert_eq!(Trap::at(0xF000_F7F8), Some(Trap::TERMINATE_PROCESS));
        assert!(Trap::is_exit(0xF000_F7F8, 0x42));
        assert!(!Trap::is_exit(0xF000_F7F8, 0x41), "another handle");
        assert!(!Trap::is_exit(0xF000_F7FC, 0x42), "another function");
    }

    #[test]
    fn only_the_reserved_range_is_a_call() {
        assert_eq!(Trap::at(0xF001_0000), Some(Trap { set: 0, method: 0 }));
        assert_eq!(Trap::at(0xF000_0000), Some(Trap { set: 64, method: 0 }));
        for pc in [0, 0x1_0000, 0xEFFF_FFFC, 0xF001_0004, 0xF000_F7FA, u32::MAX] {
            assert_eq!(Trap::at(pc), None, "{pc:#x}");
        }
    }
}
