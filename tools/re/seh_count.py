"""Counts how the error handlers in Windows CE ARM programs are described and
entered (docs/hw/ce-exceptions.md). It prints counts only: no code, no names
of functions, nothing kept.

    python -I tools/re/seh_count.py <folder> [<folder>...]

Each folder is counted by itself, then all of them together; the same file
twice is counted once. What it reads of an instruction is which registers it
uses, from the ARM Architecture Reference Manual's encodings.
"""

import collections
import hashlib
import os
import struct
import sys

SP, LR, PC = 13, 14, 15


def u16(b, o):
    return struct.unpack_from("<H", b, o)[0]


def u32(b, o):
    return struct.unpack_from("<I", b, o)[0]


class Image:
    """A PE32 file for ARM: its sections, imports and function table."""

    def __init__(self, b):
        self.b = b
        e = u32(b, 0x3C)
        if b[e : e + 4] != b"PE\0\0" or u16(b, e + 4) not in (0x1C0, 0x1C2):
            raise ValueError
        self.base, self.size = u32(b, e + 52), u32(b, e + 80)
        at = e + 24 + u16(b, e + 20)
        self.sections = [
            struct.unpack_from("<IIII", b, at + 40 * i + 8) for i in range(u16(b, e + 6))
        ]
        self.imports = self.read_imports(u32(b, e + 24 + 96 + 8))
        self.table = struct.unpack_from("<II", b, e + 24 + 96 + 24)

    def off(self, rva):
        for _, va, size, raw in self.sections:
            if va <= rva < va + size and raw + rva - va + 4 <= len(self.b):
                return raw + rva - va
        return None

    def inside(self, va):
        return self.base <= va < self.base + self.size

    def word(self, va):
        o = self.off(va - self.base) if self.inside(va) else None
        return None if o is None else u32(self.b, o)

    def read_imports(self, rva):
        """Import slot -> (library, number or name)."""
        slots, o = {}, self.off(rva) if rva else None
        text = lambda o: self.b[o : self.b.index(0, o)].decode("latin1")
        try:
            while o and u32(self.b, o + 12):
                dll = text(self.off(u32(self.b, o + 12))).lower()
                iat = u32(self.b, o + 16)
                names = u32(self.b, o) or iat
                k = 0
                while v := u32(self.b, self.off(names + 4 * k)):
                    slots[self.base + iat + 4 * k] = (
                        dll,
                        v & 0xFFFF if v >> 31 else text(self.off(v) + 2),
                    )
                    k += 1
                o += 20
        except (TypeError, ValueError, struct.error):
            pass  # a damaged list: what was read of it
        return slots

    def functions(self):
        """(start, prolog, length, arm, has a handler)."""
        rva, size = self.table
        o = self.off(rva) if size else None
        for k in range(size // 8 if o is not None else 0):
            if o + 8 * k + 8 > len(self.b):
                return
            start, w = struct.unpack_from("<II", self.b, o + 8 * k)
            if self.inside(start):
                yield start, w & 0xFF, w >> 8 & 0x3FFFFF, w >> 30 & 1, w >> 31


def uses(op):
    """Registers an ARM instruction reads, writes, and whether to stop."""
    r, w = set(), set()
    kind, rn, rd, rm = op >> 25 & 7, op >> 16 & 15, op >> 12 & 15, op & 15
    load = op >> 20 & 1
    if op >> 24 & 15 in (10, 11):  # a branch, or a call
        return r, w, True
    if op & 0x0FFFFFF0 == 0x012FFF10:
        return {rm}, w, True
    if kind < 2:
        if kind == 0 and op & 0x90 == 0x90:
            r.add(rn)
            r.add(rm)
            (w if load else r).add(rd)
            return r, w, False
        what = op >> 21 & 15
        if what not in (13, 15):
            r.add(rn)
        if kind == 0:
            r.add(rm)
            if op & 0x10:
                r.add(op >> 8 & 15)
        if not 8 <= what <= 11:
            w.add(rd)
        return r, w, rd == PC and PC in w
    if kind < 4:
        r.add(rn)
        if kind == 3:
            r.add(rm)
        (w if load else r).add(rd)
        return r, w, bool(rd == PC and load)
    if kind == 4:
        some = {i for i in range(16) if op >> i & 1}
        r.add(rn)
        if load:
            w |= some
        elif rn != SP:  # a push keeps a register, it doesn't use it
            r |= some
        return r, w, bool(PC in some and load)
    return r, w, True


def entry_reads(img, va):
    """r0-r12 read before written, up to the first branch or call."""
    r, w = set(), set()
    for i in range(40):
        op = img.word(va + 4 * i)
        if op is None:
            break
        a, b, stop = uses(op)
        r |= a - w
        w |= b
        if stop:
            break
    return tuple(sorted(r - {SP, LR, PC}))


def constant(op):
    turn = 2 * (op >> 8 & 15)
    return ((op & 0xFF) >> turn | (op & 0xFF) << (32 - turn)) & 0xFFFFFFFF


def frame(img, start, prolog):
    """r11 less the stack pointer on entry, as the prolog makes it."""
    depth, r11 = 0, None
    for i in range(prolog):
        op = img.word(start + 4 * i)
        if op is None:
            break
        if op & 0xFFFF0000 == 0xE92D0000:
            depth += 4 * bin(op & 0xFFFF).count("1")
        elif op & 0xFFFF0000 == 0xE52D0000:
            depth += op & 0xFFF
        elif op & 0xFFFFF000 == 0xE24DD000:
            depth += constant(op)
        elif op == 0xE1A0B00D:
            r11 = -depth
        elif op & 0xFFFFF000 == 0xE28DB000:
            r11 = constant(op) - depth
    return r11


def large_frame(img, start, prolog, c):
    """Frames whose size is loaded: how it is applied, and that it is found."""
    for i in range(prolog):
        op = img.word(start + 4 * i)
        if op is None or op & 0xFFFFFFF0 not in (0xE04DD000, 0xE08DD000):
            continue
        add, size = op >> 23 & 1, None
        for j in reversed(range(i)):
            load = img.word(start + 4 * j)
            if load is not None and load & 0xFFFFF000 == 0xE59F0000 | (op & 15) << 12:
                size = img.word(start + 4 * j + 8 + (load & 0xFFF))
                break
        good = size is not None and 0 < (-size if add else size) % 2**32 < 32 << 20
        how = "a loaded negative number added" if add else "a loaded number subtracted"
        c[f"large frame: {how}{'' if good else ', its load not found'}"] += 1


def filter_kind(img, va):
    reads = entry_reads(img, va)
    ops = [img.word(va + 4 * i) or 0 for i in range(8)]
    if ops[0] & 0xFFFFF000 == 0xE3A00000 and ops[1] == 0xE1A0F00E:
        return f"only answers {ops[0] & 0xFF}"
    if reads:
        return "reads " + ", ".join(f"r{k}" for k in reads)
    end = next((i for i, op in enumerate(ops) if op >> 24 & 15 in (10, 11)), 8)
    if end < 8:
        return "calls or branches before reading any"
    return "reads none"


def count(img, c):
    functions = list(img.functions())
    if not functions:
        return
    starts = [f[0] for f in functions]
    c["images with a table"] += 1
    c["images whose table is sorted"] += starts == sorted(starts)
    any_handler = False
    for start, prolog, length, arm, has in functions:
        if arm:
            large_frame(img, start, prolog, c)
        if not has:
            continue
        handler, data = img.word(start - 8), img.word(start - 4)
        if handler is None or data is None:
            continue
        any_handler = True
        # An import's thunk: load the slot's address, jump through it.
        what = ("the program's own", "")
        if img.word(handler) == 0xE59FC000 and img.word(handler + 4) == 0xE59CF000:
            what = img.imports.get(img.word(handler + 8), ("a thunk not in the import list", ""))
        c[f"handler: {what[0]} {what[1]}".rstrip()] += 1
        if what not in (("coredll.dll", 87), ("coredll.dll", "__C_specific_handler")):
            continue
        n, end = img.word(data), start + length * (4 if arm else 2)
        if n is None or n > 64:
            c["C data: no sane count"] += 1
            continue
        r11, ranges = frame(img, start, prolog), []
        for i in range(n):
            a, z, code, jump = (img.word(data + 4 + 16 * i + 4 * k) for k in range(4))
            if None in (a, z, code, jump) or not (start <= a <= z <= end):
                c["C range: outside its function"] += 1
                continue
            c["C range: inside its function"] += 1
            ranges.append((a, z))
            kind = "filter" if jump else "finally"
            c[f"{kind}: {filter_kind(img, code)}"] += 1
            steps = [img.word(code + 4 * k) or 0 for k in range(4)]
            for op in steps:
                if op & 0xFFFFF000 == 0xE24BB000:
                    same = r11 == -(op & 0xFFF)
                    c[f"{kind}: its step of r11 {'is' if same else 'IS NOT'} its parent's"] += 1
            if jump:
                body = start + 4 * prolog <= jump <= end
                c[f"except block: {'in' if body else 'NOT in'} its parent's body"] += 1
                c["except block: reads " + ", ".join(f"r{k}" for k in entry_reads(img, jump))] += 1
        for i, (a, z) in enumerate(ranges):
            for a2, z2 in ranges[i + 1 :]:
                if a2 <= a and z <= z2:
                    c["nested ranges: the inner one listed first"] += 1
                elif a <= a2 and z2 <= z:
                    c["nested ranges: the OUTER one listed first"] += 1
    c["images with handlers"] += any_handler


def main(folders):
    seen, total = set(), collections.Counter()
    for folder in folders:
        c = collections.Counter()
        for at, _, files in os.walk(folder):
            for f in files:
                if not f.lower().endswith((".exe", ".dll")):
                    continue
                with open(os.path.join(at, f), "rb") as h:
                    b = h.read()
                mark = hashlib.sha256(b).digest()
                if b[:2] != b"MZ" or mark in seen:
                    continue
                seen.add(mark)
                try:
                    img = Image(b)
                except (ValueError, struct.error):
                    continue
                c["images"] += 1
                count(img, c)
        total.update(c)
        show(folder, c)
    show("all together", total)


def show(name, c):
    print(f"== {name}")
    for k in sorted(c):
        print(f"  {c[k]:7}  {k}")


main(sys.argv[1:])
