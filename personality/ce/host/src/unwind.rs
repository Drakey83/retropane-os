//! Who called the function a fault is in, and which handler it has: the
//! first half of an old program's `__try` (ADR-0043 rule 6).
//!
//! The facts are Microsoft's public ones (Windows CE 5.0: `PDATA`,
//! `PDATA_EH`, Virtual Unwinding): a sorted table of functions in the file,
//! and the frame found by undoing each function's first instructions.
//!
//! Rule 0. The documented unwinder searches those instructions three times,
//! for the registers' save, the frame pointer and the stack's step. Ours
//! undoes them once, last to first, which is the same answer for a fault in
//! the middle of them, a case the documentation treats apart. Nothing here
//! trusts the program: a table or a stack that makes no sense is `None`.

/// The registers `r0`-`r15` as they were in one function.
pub type Registers = [u32; 16];

const SP: usize = 13;
const LR: usize = 14;
const PC: usize = 15;

/// One function of the program, by its table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Function {
    /// Its first instruction.
    pub start: u32,
    /// Where its first instructions, those that make the frame, end.
    pub body: u32,
    /// Just past its last.
    pub end: u32,
    /// Thumb instructions, not ARM ones.
    pub thumb: bool,
    /// Its handler and the handler's data, if it has one.
    pub handler: Option<(u32, u32)>,
}

/// The function `pc` is in, from the `count` entries at `table` (`.pdata`).
/// `read`: a word of the program's memory, `None` where there is none.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn function(
    table: u32,
    count: u32,
    pc: u32,
    read: &impl Fn(u32) -> Option<u32>,
) -> Option<Function> {
    let start_of = |k: u32| read(table.checked_add(k.checked_mul(8)?)?);
    // The last one starting at or before `pc`.
    let (mut lo, mut hi) = (0, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if start_of(mid)? <= pc {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let k = lo.checked_sub(1)?;
    let start = start_of(k)?;
    let word = read(table + 8 * k + 4)?;
    let thumb = word & 1 << 30 == 0;
    let each = if thumb { 2 } else { 4 };
    let len = word >> 8 & 0x3F_FFFF;
    let end = start.checked_add(len * each)?;
    // (a length of 0: longer than the field holds, with the handler's words)
    if len != 0 && pc >= end {
        return None;
    }
    let handler = if word >> 31 != 0 || len == 0 {
        let at = start.checked_sub(8)?;
        Some((read(at)?, read(at + 4)?)).filter(|h| h.0 != 0)
    } else {
        None
    };
    Some(Function {
        start,
        body: start.checked_add((word & 0xFF) * each)?,
        end,
        thumb,
        handler,
    })
}

/// `r` as it was in the caller of the function it is in: `f`, or `None`, a
/// function with no entry, which moved nothing.
#[must_use]
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
pub fn caller(
    r: &Registers,
    f: Option<&Function>,
    read: &impl Fn(u32) -> Option<u32>,
) -> Option<Registers> {
    let mut r = *r;
    if let Some(f) = f {
        let each = if f.thumb { 2 } else { 4 };
        let mut at = r[PC].min(f.body);
        while at > f.start {
            at -= each;
            if f.thumb {
                let pair = read(at & !3)?;
                undo_thumb(&mut r, at, (pair >> (8 * (at & 2))) as u16, f.start, read)?;
            } else {
                undo_arm(&mut r, read(at)?, at, f.start, read)?;
            }
        }
    }
    r[PC] = r[LR] & !1;
    Some(r)
}

/// The registers of `list` back from the stack, lowest first. The stack
/// pointer and `pc` are only stepped over.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn pop(r: &mut Registers, list: u32, read: &impl Fn(u32) -> Option<u32>) -> Option<()> {
    let mut sp = r[SP];
    for k in (0..16).filter(|k| list & 1 << k != 0) {
        let v = read(sp)?;
        if k != SP && k != PC {
            r[k] = v;
        }
        sp = sp.checked_add(4)?;
    }
    r[SP] = sp;
    Some(())
}

/// An ARM instruction's 8-bit constant and its rotation.
const fn constant(op: u32) -> u32 {
    (op & 0xFF).rotate_right((op >> 8 & 15) * 2)
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn undo_arm(
    r: &mut Registers,
    op: u32,
    at: u32,
    start: u32,
    read: &impl Fn(u32) -> Option<u32>,
) -> Option<()> {
    if op & 0xFFFF_0000 == 0xE92D_0000 {
        // stmdb sp!, {list}
        pop(r, op & 0xFFFF, read)?;
    } else if op & 0xFFFF_0000 == 0xE52D_0000 {
        // str rd, [sp, #-n]!
        let rd = (op >> 12 & 15) as usize;
        if rd != SP && rd != PC {
            r[rd] = read(r[SP])?;
        }
        r[SP] = r[SP].checked_add(op & 0xFFF)?;
    } else if op & 0xFFFF_F000 == 0xE24D_D000 {
        // sub sp, sp, #n
        r[SP] = r[SP].checked_add(constant(op))?;
    } else if op & 0xFFFF_FFF0 == 0xE04D_D000 || op & 0xFFFF_FFF0 == 0xE08D_D000 {
        // sub sp, sp, rm, or add with minus the size (Microsoft's own way):
        // a frame too large for a constant, loaded before
        let add = op & 0x0080_0000 != 0;
        let rm = op & 15;
        let mut k = at;
        while k > start {
            k -= 4;
            let load = read(k)?;
            // ldr rm, [pc, #n]
            if load & 0xFFFF_F000 == 0xE59F_0000 | rm << 12 {
                let n = read(k.checked_add(8 + (load & 0xFFF))?)?;
                r[SP] = r[SP].checked_add(if add { n.wrapping_neg() } else { n })?;
                return Some(());
            }
        }
        return None;
    } else if op == 0xE1A0_B00D {
        // mov r11, sp: from here on r11 knows, whatever the body did to sp
        r[SP] = r[11];
    } else if op & 0xFFFF_F000 == 0xE28D_B000 {
        // add r11, sp, #n
        r[SP] = r[11].checked_sub(constant(op))?;
    }
    Some(())
}

#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn undo_thumb(
    r: &mut Registers,
    at: u32,
    op: u16,
    start: u32,
    read: &impl Fn(u32) -> Option<u32>,
) -> Option<()> {
    let op = u32::from(op);
    if op & 0xFE00 == 0xB400 {
        // push {list}, lr with bit 8
        pop(r, op & 0xFF | (op & 0x100) << 6, read)?;
    } else if op & 0xFF80 == 0xB080 {
        // sub sp, #n
        r[SP] = r[SP].checked_add((op & 0x7F) * 4)?;
    } else if op & 0xFF87 == 0x4485 {
        // add sp, rm: rm loaded before with minus the frame's size
        let rm = op >> 3 & 15;
        let mut k = at;
        while k > start {
            k -= 2;
            let load = read(k & !3)? >> (8 * (k & 2)) & 0xFFFF;
            // ldr rm, [pc, #n]
            if load & 0xFF00 == 0x4800 | rm << 8 {
                let n = read((k & !3).checked_add(4 + (load & 0xFF) * 4)?)?;
                r[SP] = r[SP].wrapping_sub(n);
                return Some(());
            }
        }
        return None;
    } else if op == 0x466F {
        // mov r7, sp
        r[SP] = r[7];
    } else if op & 0xFF00 == 0xAF00 {
        // add r7, sp, #n
        r[SP] = r[7].checked_sub((op & 0xFF) * 4)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Memory of a few words; code from `at` on.
    struct Ram(BTreeMap<u32, u32>);
    impl Ram {
        fn new(parts: &[(u32, &[u32])]) -> Self {
            let words = parts.iter().flat_map(|(at, w)| {
                w.iter()
                    .enumerate()
                    .map(move |(i, v)| (at + 4 * i as u32, *v))
            });
            Self(words.collect())
        }
        fn read(&self) -> impl Fn(u32) -> Option<u32> + '_ {
            |a| self.0.get(&a).copied()
        }
    }

    /// `prolog`, `len` in instructions.
    const fn entry(prolog: u32, len: u32, arm: bool, handler: bool) -> u32 {
        prolog | len << 8 | (arm as u32) << 30 | (handler as u32) << 31
    }

    #[test]
    fn a_function_is_found_with_its_handler() {
        let ram = Ram::new(&[
            (0x100, &[0x1000, entry(2, 4, true, false)]),
            (0x108, &[0x1020, entry(1, 8, false, true)]),
            (0x1018, &[0x7000, 0x7100]),
        ]);
        let at = |pc| function(0x100, 2, pc, &ram.read());
        assert_eq!(at(0xFFF), None);
        let f = at(0x100F).unwrap();
        assert_eq!((f.start, f.body, f.end), (0x1000, 0x1008, 0x1010));
        assert_eq!((f.thumb, f.handler), (false, None));
        assert_eq!(at(0x1010), None, "between two");
        let f = at(0x1020).unwrap();
        assert_eq!((f.body, f.end, f.thumb), (0x1022, 0x1030, true));
        assert_eq!(f.handler, Some((0x7000, 0x7100)));
        assert_eq!(at(0x1030), None);
        assert_eq!(function(0x100, 0, 0x1000, &ram.read()), None);
        assert_eq!(function(0x9000, 5, 0x1000, &ram.read()), None, "no table");
    }

    /// Runs `code`'s frame-making by hand would prove little: the states
    /// after each instruction are given, and each must unwind to the start.
    fn every_step(code: &[u32], thumb: bool, body: u32, stack: &[u32], steps: &[Registers]) {
        let ram = Ram::new(&[(0x1000, code), (0x8000 - 4 * stack.len() as u32, stack)]);
        let f = Function {
            start: 0x1000,
            body,
            end: 0x1100,
            thumb,
            handler: None,
        };
        let mut want = steps[0];
        want[PC] = want[LR] & !1;
        for (i, r) in steps.iter().enumerate() {
            let got = caller(r, Some(&f), &ram.read()).unwrap();
            // (r0-r3 and r12 are nobody's across a call)
            assert_eq!(got[4..12], want[4..12], "step {i}");
            assert_eq!(got[13..], want[13..], "step {i}");
        }
    }

    fn start() -> Registers {
        let mut r = core::array::from_fn(|k| 0x100 + k as u32);
        r[SP] = 0x8000;
        r[LR] = 0x2004;
        r[PC] = 0x1000;
        r
    }

    #[test]
    fn an_arm_frame_unwinds_from_every_instruction() {
        // mov r12, sp; stmdb sp!, {r0-r3}; stmdb sp!, {r4, r11, r12, lr};
        // add r11, sp, #16; sub sp, sp, #8
        let code = [
            0xE1A0_C00D,
            0xE92D_000F,
            0xE92D_5810,
            0xE28D_B010,
            0xE24D_D008,
        ];
        let stack = [0x104, 0x10B, 0x8000, 0x2004, 0x100, 0x101, 0x102, 0x103];
        let mut steps = vec![start()];
        let mut next = |f: &dyn Fn(&mut Registers)| {
            let mut r = *steps.last().unwrap();
            r[PC] += 4;
            f(&mut r);
            steps.push(r);
        };
        next(&|r| r[12] = r[SP]);
        next(&|r| r[SP] -= 16);
        next(&|r| r[SP] -= 16);
        next(&|r| r[11] = r[SP] + 16);
        next(&|r| r[SP] -= 8);
        // The body: other values in the saved registers, room made on the
        // stack (`_alloca`), a call's return address in lr.
        next(&|r| (r[4], r[LR], r[SP]) = (1, 2, r[SP] - 0x40));
        every_step(&code, false, 0x1014, &stack, &steps);
    }

    #[test]
    fn a_large_arm_frame_reads_its_size() {
        // stmdb sp!, {r4, lr}; ldr r12, [pc, #8]; sub sp, sp, r12; ...; size
        for (step, size) in [
            (0xE04D_D00C, 0x5000),
            (0xE08D_D00C, 0x5000_u32.wrapping_neg()),
        ] {
            large(step, size);
        }
    }

    fn large(step: u32, size: u32) {
        let code = [0xE92D_4010, 0xE59F_C008, step, 0, 0, size];
        let mut steps = vec![start(); 4];
        for (i, r) in steps.iter_mut().enumerate() {
            r[PC] += 4 * i as u32;
            r[SP] -= if i > 0 { 8 } else { 0 };
        }
        steps[3][SP] -= 0x5000;
        every_step(&code, false, 0x100C, &[0x104, 0x2004], &steps);
    }

    #[test]
    fn a_thumb_frame_unwinds_from_every_instruction() {
        // push {r4, r7, lr}; sub sp, #8; add r7, sp, #8 | (padding)
        let code = [0xB082_B590, 0x0000_AF02];
        let stack = [0x104, 0x107, 0x2005];
        let mut r = start();
        r[LR] = 0x2005;
        let mut steps = vec![r];
        r[PC] += 2;
        r[SP] -= 12;
        steps.push(r);
        r[PC] += 2;
        r[SP] -= 8;
        steps.push(r);
        r[PC] += 2;
        r[7] = r[SP] + 8;
        steps.push(r);
        r[PC] += 20;
        (r[4], r[LR], r[SP]) = (9, 9, r[SP] - 0x20);
        steps.push(r);
        every_step(&code, true, 0x1006, &stack, &steps);
    }

    #[test]
    fn a_leaf_and_a_broken_stack() {
        let ram = Ram::new(&[(0x1000, &[0xE92D_4010])]);
        let mut r = start();
        let up = caller(&r, None, &ram.read()).unwrap();
        assert_eq!((up[PC], up[SP]), (0x2004, 0x8000));
        let f = Function {
            start: 0x1000,
            body: 0x1004,
            end: 0x1010,
            thumb: false,
            handler: None,
        };
        r[PC] = 0x1008;
        for sp in [0x8000, u32::MAX - 3] {
            r[SP] = sp;
            assert_eq!(caller(&r, Some(&f), &ram.read()), None);
        }
    }
}
