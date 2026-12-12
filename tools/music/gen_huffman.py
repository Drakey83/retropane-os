"""Layer III's Huffman tables for rp-mp3 (R708 step 4), generated and proven.

The tables are ISO/IEC 11172-3 Annex B's. They are read, as data and never
run, from two public decoders kept outside the repository
(local/music-src/: pdmp3, public domain, and puremp3, MIT), both holding
the reference decoder's tree form. Each table is proven before use:

- its tree is a complete prefix code (the Kraft sum exactly 1: no code
  word missing, none unreachable);
- it holds every value of its size exactly once (2x2 to 16x16 pairs, or
  the 16 quadruples);
- the two copies give the same code word for every value (a copy's
  transcription slip shows here).

Then it builds what the XScale decodes from (rule 0: computed offline): per
table, a first-level lookup on up to 8 bits and sub-tables below it, so a
code word is found in one or two reads instead of a bit at a time.

Entry format (u16): a leaf is bit 15 clear, the bits used at this level in
11..8, x in 7..4, y in 3..0 (a quadruple's vwxy in 3..0); a link is bit 15
set, the sub-table's width in 14..11 and its offset from the table's start
in 10..0.

Usage: python -I tools/music/gen_huffman.py [--check]
(--check: compare the generated file with the one in the repository).
"""

import re
import sys
from fractions import Fraction
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "local" / "music-src"
OUT = ROOT / "services" / "mp3" / "src" / "huffman_tables.rs"

# Each table's values: pairs 0..n by 0..n, or the quadruples (n 16, x 0).
SIZES = {
    1: 2, 2: 3, 3: 3, 5: 4, 6: 4, 7: 6, 8: 6, 9: 6, 10: 8, 11: 8, 12: 8,
    13: 16, 15: 16, 16: 16, 24: 16, 32: 16, 33: 16,
}
QUADS = (32, 33)
FIRST = 8  # first-level width at most


def numbers(text):
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    text = re.sub(r"//[^\n]*", "", text)
    return [int(n, 0) for n in re.findall(r"0x[0-9a-fA-F]+|\b\d+\b", text)]


def pdmp3():
    """Table number -> its tree, from pdmp3's flat array and its index."""
    c = (SRC / "pdmp3" / "pdmp3.c").read_text(encoding="utf-8")
    flat = numbers(re.search(r"g_huffman_table\[\]\s*=\s*\{(.*?)\};", c, re.S).group(1))
    index = re.search(r"g_huffman_main\s*\[34\]\s*=\s*\{(.*?)\};", c, re.S).group(1)
    out = {}
    for m in re.finditer(r"\{\s*(NULL|g_huffman_table\s*(?:\+(\d+))?)\s*,\s*(\d+)\s*,\s*(\d+)\s*\}\s*,\s*/\*\s*Table\s+(\d+)", index):
        if m.group(1) == "NULL":
            continue
        at, n, t = int(m.group(2) or 0), int(m.group(3)), int(m.group(5))
        out[t] = flat[at : at + n]
    return out, flat


def puremp3():
    rs = (SRC / "puremp3" / "tables.rs").read_text(encoding="utf-8")
    body = rs[rs.index("pub const HUFFMAN_TABLES") :]
    shared = {
        m.group(1): numbers(m.group(2))
        for m in re.finditer(r"const (HUFFMAN_TABLES_LIN_\d): \[u16; \d+\] = \[(.*?)\];", rs, re.S)
    }
    out = {}
    for m in re.finditer(r"// Table (\d+)\s*HuffmanTable \{\s*(?://[^\n]*\s*)?data: &(\[(.*?)\]|\w+)", body, re.S):
        data = numbers(m.group(3)) if m.group(3) is not None else shared[m.group(2)]
        if data:
            out[int(m.group(1))] = data
    return out


def table_b():
    """Quadruples table B as the standard defines it: four bits, each
    value's code its own bits inverted."""
    return {v: format(15 - v, "04b") for v in range(16)}


def walk(tree):
    """The tree's code words: value -> bit string, as the reference walks it."""
    codes = {}

    def go(point, prefix):
        if len(prefix) > 24:
            raise ValueError("a path longer than any code word")
        e = tree[point]
        if e & 0xFF00 == 0:
            v = e & 0xFF
            if v in codes:
                raise ValueError(f"value {v:02X} twice")
            codes[v] = prefix
            return
        for bit, part in (("0", e >> 8), ("1", e & 0xFF)):
            p = point
            while (tree[p] >> 8 if bit == "0" else tree[p] & 0xFF) >= 250:
                p += tree[p] >> 8 if bit == "0" else tree[p] & 0xFF
            p += tree[p] >> 8 if bit == "0" else tree[p] & 0xFF
            go(p, prefix + bit)

    go(0, "")
    return codes


def prove(t, codes):
    n = SIZES[t]
    if t in QUADS:
        want = set(range(16))
    else:
        want = {x << 4 | y for x in range(n) for y in range(n)}
    if set(codes) != want:
        raise ValueError(f"table {t}: values {sorted(set(codes) ^ want)} missing or extra")
    kraft = sum(Fraction(1, 2 ** len(c)) for c in codes.values())
    if kraft != 1:
        raise ValueError(f"table {t}: Kraft sum {kraft}, not a complete code")
    words = sorted(codes.values())
    for a, b in zip(words, words[1:]):
        if b.startswith(a):
            raise ValueError(f"table {t}: {a} is a prefix of {b}")


def build(codes):
    """The lookup entries for one table (see the module doc)."""
    entries = []

    def level(group, width):
        # group: [(rest of code, value)], every rest non-empty
        at = len(entries)
        entries.extend([None] * (1 << width))
        subs = {}
        for rest, v in group:
            if len(rest) <= width:
                pad = width - len(rest)
                base = int(rest, 2) << pad
                for k in range(1 << pad):
                    assert entries[at + base + k] is None
                    entries[at + base + k] = len(rest) << 8 | v
            else:
                subs.setdefault(int(rest[:width], 2), []).append((rest[width:], v))
        for key, sub in sorted(subs.items()):
            w = min(max(len(r) for r, _ in sub), FIRST)
            off = level(sub, w)
            assert off < 1 << 11 and w < 16
            entries[at + key] = 0x8000 | w << 11 | off
        assert None not in entries[at : at + (1 << width)], "a hole in a level"
        return at

    width = min(max(len(c) for c in codes.values()), FIRST)
    level([(c, v) for v, c in codes.items()], width)
    return width, entries


def generate():
    a, flat = pdmp3()
    b = puremp3()
    tables = {}
    notes = []
    for t in sorted(SIZES):
        if t == 33:
            std = table_b()
            prove(t, std)
            for name, copy in (("pdmp3", a), ("puremp3", b)):
                try:
                    got = walk(copy[t])
                    prove(t, got)
                    same = "the same" if got == std else "different codes (" + ", ".join(f"{v}:{got[v]}" for v in range(3)) + " ...)"
                except (ValueError, IndexError, KeyError) as e:
                    same = f"no proper table ({e})"
                notes.append(f"table 33 (quadruples B) from the standard's rule; {name}'s: {same}")
            tables[t] = std
            continue
        cb = walk(b[t])
        prove(t, cb)
        try:
            ca = walk(a[t])
            prove(t, ca)
            agree = ca == cb
        except (ValueError, IndexError) as e:
            agree = False
            ca = None
            notes.append(f"pdmp3's table {t} fails its proof ({e})")
        if not agree and ca is not None:
            raise SystemExit(f"table {t}: the two copies differ")
        if ca is None:
            # pdmp3's index points elsewhere: its data, found by puremp3's
            # tree, must still be in its flat array
            data = b[t]
            at = next(i for i in range(len(flat)) if flat[i : i + len(data)] == data)
            notes.append(f"table {t}'s tree found in pdmp3's array at {at}, the same as puremp3's")
        tables[t] = cb
    return tables, notes


def rust(tables, notes):
    lines = [
        "// Generated by tools/music/gen_huffman.py: do not edit. ISO/IEC 11172-3",
        "// Annex B's Huffman tables, each proven a complete prefix code holding",
        "// every value once, two copies compared; laid out for one- or two-read",
        "// lookups (the entry format: the generator's doc).",
    ]
    for n in notes:
        lines.append(f"// {n}")
    lines.append("")
    lines.append("/// A table's first-level width and its entries.")
    lines.append("pub type Table = (u32, &'static [u16]);")
    lines.append("")
    names = {}
    for t, codes in tables.items():
        width, entries = build(codes)
        name = f"T{t}"
        names[t] = name
        lines.append(f"/// Table {t}: {len(codes)} values, the longest code {max(len(c) for c in codes.values())} bits.")
        lines.append(f"pub static {name}: Table = ({width}, &[")
        for i in range(0, len(entries), 12):
            lines.append("    " + " ".join(f"0x{e:04X}," for e in entries[i : i + 12]))
        lines.append("]);")
    lines.append("")
    lines.append("/// The code words themselves, for the tests' encoder: (table, value,")
    lines.append("/// code, length).")
    lines.append("#[cfg(test)]")
    lines.append("pub static CODES: &[(u8, u8, u32, u8)] = &[")
    for t, codes in tables.items():
        for v, c in sorted(codes.items()):
            lines.append(f"    ({t}, 0x{v:02X}, 0b{c}, {len(c)}),")
    lines.append("];")
    return "\n".join(lines) + "\n"


def main():
    tables, notes = generate()
    text = rust(tables, notes)
    if "--check" in sys.argv:
        if OUT.read_text(encoding="utf-8") != text:
            raise SystemExit(f"{OUT} differs from the generator's output")
        print("same")
        return
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    for n in notes:
        print(n)
    print(f"{OUT}: {len(tables)} tables proven, {sum(len(c) for c in tables.values())} code words")


if __name__ == "__main__":
    main()
