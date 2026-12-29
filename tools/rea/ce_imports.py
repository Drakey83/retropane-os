#!/usr/bin/env python3
"""What Ghidra needs to read a Windows CE ROM module by name (R740).

    python -I tools/rea/ce_imports.py <module.dll> <out.tsv> <dll folder>...

A module kept in a CE ROM has its writable sections placed at a fixed RAM
address, not at its image base, and imports `coredll.dll` by number. Ghidra
sees neither, so every system call decompiles as a jump through an unknown
address with its arguments lost. This writes one tab-separated file for
`CeDecompile.java`:

    S <real address> <rva> <size>    a section the ROM placed elsewhere
    I <real address> <dll> <name>    an import's slot, named

The real address comes from the literal pool: every import stub loads its
slot's address, so the slots' own order gives the section's placement with
no ROM header needed. Output stays under `local/` (the clean-room rule).
"""

import re
import struct
import sys
from collections import Counter
from pathlib import Path


class Pe:
    """The few PE fields used here."""

    def __init__(self, path):
        self.path = Path(path)
        self.d = d = self.path.read_bytes()
        o = struct.unpack_from("<I", d, 0x3C)[0]
        count, opt = struct.unpack_from("<H", d, o + 6)[0], struct.unpack_from("<H", d, o + 20)[0]
        self.base = struct.unpack_from("<I", d, o + 24 + 28)[0]
        self.dirs = [struct.unpack_from("<II", d, o + 24 + 96 + i * 8) for i in range(16)]
        self.secs = []
        for i in range(count):
            s = o + 24 + opt + i * 40
            vsize, rva, raw, at = struct.unpack_from("<IIII", d, s + 8)
            flags = struct.unpack_from("<I", d, s + 36)[0]
            self.secs.append((rva, vsize, raw, at, flags))

    def at(self, rva):
        """File offset of an RVA, or None in a section's zeroed tail."""
        for start, vsize, raw, at, _ in self.secs:
            if start <= rva < start + max(vsize, raw):
                return at + rva - start if rva - start < raw else None
        return None

    def u32(self, rva):
        o = self.at(rva)
        return struct.unpack_from("<I", self.d, o)[0] if o is not None else 0

    def text(self, rva):
        o = self.at(rva)
        return self.d[o : self.d.index(b"\0", o)].decode("latin1") if o is not None else ""

    def exports(self):
        """Ordinal to name; an unnamed export is `<dll>_<ordinal>`."""
        rva = self.dirs[0][0]
        if not rva:
            return {}
        first, funcs, names = (self.u32(rva + k) for k in (16, 20, 24))
        name_at, ord_at = self.u32(rva + 32), self.u32(rva + 36)
        out = {first + i: f"{self.path.stem}_{first + i}" for i in range(min(funcs, 8192))}
        for i in range(min(names, 8192)):
            o = self.at(ord_at + i * 2)
            if o is not None:
                out[first + struct.unpack_from("<H", self.d, o)[0]] = self.text(self.u32(name_at + i * 4))
        return out

    def imports(self):
        """Each imported function's (slot RVA, dll, ordinal or name)."""
        rva, out = self.dirs[1][0], []
        while rva and self.u32(rva + 12):
            names, dll, slots = self.u32(rva), self.text(self.u32(rva + 12)), self.u32(rva + 16)
            for i in range(4096):
                v = self.u32((names or slots) + i * 4)
                if not v:
                    break
                out.append((slots + i * 4, dll, v & 0xFFFF if v >> 31 else self.text(v + 2)))
            rva += 20
        return out


def placed(pe):
    """Where the ROM put each writable section: {rva: real address}."""
    words = Counter()
    for _, _, raw, at, flags in pe.secs:
        if flags & 0x20:  # code: the literal pools
            words.update(struct.unpack_from(f"<{raw // 4}I", pe.d, at))
    slots = [s for s, _, _ in pe.imports()]
    out = {}
    for rva, vsize, _, _, flags in pe.secs:
        if not flags & 0x80000000:
            continue
        mine = {s - rva for s in slots if rva <= s < rva + vsize}
        votes = Counter()
        for w in words:
            if w % 4 == 0 and any((w - m) % 0x1000 == 0 for m in mine):
                for m in mine:
                    if (w - m) % 0x1000 == 0:
                        votes[w - m] += 1
        if votes:
            real, n = votes.most_common(1)[0]
            # most slots must be loaded from that placement, or it is chance
            if n >= max(2, len(mine) // 2) and real != pe.base + rva:
                out[rva] = real
    return out


def main():
    module, out, *folders = sys.argv[1:]
    pe = Pe(module)
    move = placed(pe)
    lines = [f"S\t{real:x}\t{rva:x}\t{next(s[1] for s in pe.secs if s[0] == rva):x}" for rva, real in move.items()]
    tables, named = {}, 0
    for slot, dll, what in pe.imports():
        if isinstance(what, int):
            key = dll.lower()
            if key not in tables:
                found = [f for d in folders for f in Path(d).iterdir() if f.name.lower() == key]
                tables[key] = Pe(found[0]).exports() if found else {}
            what = tables[key].get(what, f"{re.sub(r'[.].*', '', dll)}_{what}")
        named += 1
        rva = next((r for r, v, *_ in pe.secs if r <= slot < r + v), None)
        real = move.get(rva, pe.base + (rva or 0)) + slot - (rva or 0)
        lines.append(f"I\t{real:x}\t{dll}\t{what}")
    Path(out).write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{pe.path.name}: {len(move)} sections placed, {named} imports named")


if __name__ == "__main__":
    main()
