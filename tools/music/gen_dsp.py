"""Layer III's transform constants for rp-mp3 (R708 step 4), generated and proven.

Computed offline (rule 0): every cosine and window from its formula in
double precision, rounded once to fixed point, so nothing is typed. The
one table that isn't a formula, the synthesis window D (ISO/IEC 11172-3
table B.3: integers over 65,536), is read as data from three copies and
compared value by value: pdmp3 (public domain) and puremp3 (MIT), kept in
local/music-src, and FFmpeg's compiled table, found in the installed
ffmpeg.exe by D's opening values.

Formats: cosines and windows Q30 (1.0 = 2^30); the alias butterflies Q31;
D as its integers (Q16).

Usage: python -I tools/music/gen_dsp.py [--check]
"""

import math
import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "local" / "music-src"
OUT = ROOT / "services" / "mp3" / "src" / "dsp_tables.rs"
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

# The alias reduction's coefficients (ISO/IEC 11172-3 table B.9), as
# ten-thousandths; pdmp3's copy carries them in a comment and its cs/ca.
CI = [-6000, -5350, -3300, -1850, -950, -410, -142, -37]


def floats(text):
    return [float(x) for x in re.findall(r"-?\d+\.\d+(?:[eE]-?\d+)?", text)]


def window_d():
    notes = []
    c = (SRC / "pdmp3" / "pdmp3.c").read_text(encoding="utf-8")
    a = floats(re.search(r"g_synth_dtbl\[512\]\s*=\s*\{(.*?)\}", c, re.S).group(1))
    rs = (SRC / "puremp3" / "tables.rs").read_text(encoding="utf-8")
    b = floats(re.search(r"SYNTH_DTBL: \[f32; 512\] = \[(.*?)\];", rs, re.S).group(1))
    assert len(a) == 512 and len(b) == 512, (len(a), len(b))
    ints = []
    for i, (x, y) in enumerate(zip(a, b)):
        n = round(x * 65536)
        if abs(x * 65536 - n) > 0.01 or abs(y * 65536 - n) > 0.01:
            raise SystemExit(f"D[{i}]: {x} and {y} aren't the same integer over 65,536")
        ints.append(n)
    # FFmpeg's copy: its first 257 values (the rest follow by symmetry)
    import mmap

    with open(FFMPEG, "rb") as f:
        m = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
        head = struct.pack("<24i", *ints[:24])
        at = m.find(head)
        if at < 0:
            raise SystemExit("D's opening values aren't in ffmpeg.exe")
        ff = list(struct.unpack("<257i", m[at : at + 257 * 4]))
    diff = [i for i in range(257) if ff[i] != ints[i]]
    if diff:
        raise SystemExit(f"D: FFmpeg differs at {diff[:8]}")
    notes.append("D: pdmp3, puremp3 and FFmpeg agree on every value FFmpeg keeps (0 to 256)")
    # the standard's symmetry: D[512 - i] = -D[i], but for every 64th
    sym = [i for i in range(1, 256) if (ints[512 - i] != -ints[i]) != (i % 64 == 0)]
    if sym:
        raise SystemExit(f"D's symmetry breaks at {sym[:8]}")
    notes.append("D[512 - i] = -D[i] for every i not a multiple of 64 (the standard's symmetry), checked")
    return ints, notes


def q(x, bits):
    v = round(x * (1 << bits))
    assert -(1 << 31) <= v < (1 << 31), x
    return v


def tables():
    out = {}
    out["IMDCT_LONG"] = [
        [q(math.cos(math.pi / 72 * (2 * i + 1 + 18) * (2 * k + 1)), 30) for k in range(18)] for i in range(36)
    ]
    out["IMDCT_SHORT"] = [
        [q(math.cos(math.pi / 24 * (2 * i + 1 + 6) * (2 * k + 1)), 30) for k in range(6)] for i in range(12)
    ]
    w = [[0.0] * 36 for _ in range(4)]
    for i in range(36):
        w[0][i] = math.sin(math.pi / 36 * (i + 0.5))
    for i in range(18):
        w[1][i] = math.sin(math.pi / 36 * (i + 0.5))
    for i in range(18, 24):
        w[1][i] = 1.0
    for i in range(24, 30):
        w[1][i] = math.sin(math.pi / 12 * (i + 0.5 - 18))
    for i in range(6, 12):
        w[3][i] = math.sin(math.pi / 12 * (i + 0.5 - 6))
    for i in range(12, 18):
        w[3][i] = 1.0
    for i in range(18, 36):
        w[3][i] = math.sin(math.pi / 36 * (i + 0.5))
    for i in range(12):
        w[2][i] = math.sin(math.pi / 12 * (i + 0.5))
    out["WINDOW"] = [[q(x, 30) for x in row] for row in w]
    cs, ca = [], []
    for c in CI:
        ci = c / 10000
        cs.append(q(1 / math.sqrt(1 + ci * ci), 31))
        ca.append(q(ci / math.sqrt(1 + ci * ci), 31))
    out["ALIAS_CS"] = cs
    out["ALIAS_CA"] = ca
    # Lee's fast DCT-II: 1 / (2 cos((2k + 1) pi / 2n)) for n 32, 16, 8, 4
    # and 2 in turn (Q27: the largest is about 10.2)
    inv = []
    for n in (32, 16, 8, 4, 2):
        inv += [q(1 / (2 * math.cos((2 * k + 1) * math.pi / (2 * n))), 27) for k in range(n // 2)]
    out["DCT_INV"] = inv
    out["SYNTH_N"] = [[q(math.cos((16 + i) * (2 * k + 1) * math.pi / 64), 30) for k in range(32)] for i in range(64)]
    return out


def check_alias(cs, ca):
    # pdmp3's float cs/ca (six places) against ours
    c = (SRC / "pdmp3" / "pdmp3.c").read_text(encoding="utf-8")
    pcs = floats(re.search(r"cs\[8\]\s*=\s*\{(.*?)\}", c, re.S).group(1))
    pca = floats(re.search(r"ca\[8\]\s*=\s*\{(.*?)\}", c, re.S).group(1))
    for k in range(8):
        if abs(cs[k] / 2**31 - pcs[k]) > 2e-6 or abs(ca[k] / 2**31 - pca[k]) > 2e-6:
            raise SystemExit(f"alias {k}: ours and pdmp3's differ")
    return "the alias butterflies from table B.9's coefficients; pdmp3's cs and ca agree to six places"


def rust(d, t, notes):
    lines = [
        "// Generated by tools/music/gen_dsp.py: do not edit. Cosines and windows",
        "// computed from their formulas (Q30; the alias butterflies Q31); the",
        "// synthesis window D (Q16 integers) compared across three copies.",
    ]
    lines += [f"// {n}" for n in notes]
    lines.append("")

    def emit(name, ty, rows, per=8):
        lines.append(f"pub static {name}: {ty} = [")
        if rows and isinstance(rows[0], list):
            for row in rows:
                lines.append("    [")
                for i in range(0, len(row), per):
                    lines.append("        " + " ".join(f"{v}," for v in row[i : i + per]))
                lines.append("    ],")
        else:
            for i in range(0, len(rows), per):
                lines.append("    " + " ".join(f"{v}," for v in rows[i : i + per]))
        lines.append("];")

    lines.append("/// The 36-point IMDCT's cosines by output, then input.")
    emit("IMDCT_LONG", "[[i32; 18]; 36]", t["IMDCT_LONG"], 6)
    lines.append("/// The 12-point IMDCT's cosines by output, then input.")
    emit("IMDCT_SHORT", "[[i32; 6]; 12]", t["IMDCT_SHORT"], 6)
    lines.append("/// The windows by block type (2: the short window, 12 used).")
    emit("WINDOW", "[[i32; 36]; 4]", t["WINDOW"], 6)
    lines.append("/// The alias butterflies.")
    emit("ALIAS_CS", "[i32; 8]", t["ALIAS_CS"])
    emit("ALIAS_CA", "[i32; 8]", t["ALIAS_CA"])
    lines.append("/// Lee's fast DCT-II's factors, 1 / (2 cos((2k + 1)pi / 2n)), for n 32,")
    lines.append("/// 16, 8, 4 and 2 in turn (Q27).")
    emit("DCT_INV", "[i32; 31]", t["DCT_INV"])
    lines.append("/// The synthesis matrix, cos((16 + i)(2k + 1)pi / 64): the tests' reference")
    lines.append("/// for the fast DCT.")
    lines.append("#[cfg(test)]")
    emit("SYNTH_N", "[[i32; 32]; 64]", t["SYNTH_N"], 8)
    lines.append("/// The synthesis window D, its integers over 65,536.")
    emit("WINDOW_D", "[i32; 512]", d, 8)
    return "\n".join(lines) + "\n"


def main():
    d, notes = window_d()
    t = tables()
    notes.append(check_alias(t["ALIAS_CS"], t["ALIAS_CA"]))
    text = rust(d, t, notes)
    if "--check" in sys.argv:
        if OUT.read_text(encoding="utf-8") != text:
            raise SystemExit(f"{OUT} differs from the generator's output")
        print("same")
        return
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    for n in notes:
        print(n)
    print(OUT)


if __name__ == "__main__":
    main()
