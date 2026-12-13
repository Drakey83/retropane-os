"""AAC-LC's tables for rp-aac (R758), generated and proven.

The standard tables (ISO/IEC 14496-3 4.A: the eleven spectral codebooks,
the scale factor codebook, the scale factor bands' edges per rate, TNS's
top band per rate) are read, as data and never run, from the installed
ffmpeg.exe (the owner's, winget's Gyan build; as gen_huffman.py reads
MP3's). Nothing is taken on trust:

- the codebooks are found by their shape alone, never by remembered
  values: a run of code lengths whose Kraft sum is exactly 1 (a complete
  prefix code), beside a run of code words that each fit their length and
  that no other is a prefix of; eleven runs of 81, 81, 81, 81, 81, 81, 64,
  64, 169, 169 and 289 lengths and one of 121 sit together, and each is
  proven again here before use;
- the band edges are found as runs rising by multiples of 4 from 0 to
  1024 (long windows) or 128 (short), and each is matched to its rates by
  its band count;
- the decode is proven end to end against FFmpeg's own decoder on our own
  encoded tones (kernel/aac/src/tests.rs, tools/music/check_aac.py).

Then what the XScale decodes from (rule 0: computed offline): per codebook
a first-level lookup of 8 bits and sub-tables below it, so a code word is
found in one to three reads; the windows (sine and Kaiser-Bessel-derived,
long and short) and the IMDCT's twiddles in Q31; x^(4/3) for the values a
codebook gives directly, and 2^(k/4).

Entry format (u16): a leaf has bit 15 clear, the bits used at this level in
14..10 and the symbol in 9..0; a link has bit 15 set, the sub-table's width
in 14..11 and its offset from the table's start in 10..0.

Usage: python -I tools/music/gen_aac.py [--check]
"""

import math
import mmap
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "kernel" / "aac" / "src" / "tables.rs"
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

# Each spectral codebook: entries, dimensions, unsigned, largest value.
BOOKS = [
    (81, 4, False, 1), (81, 4, False, 1), (81, 4, True, 2), (81, 4, True, 2),
    (81, 2, False, 4), (81, 2, False, 4), (64, 2, True, 7), (64, 2, True, 7),
    (169, 2, True, 12), (169, 2, True, 12), (289, 2, True, 16),
]
FIRST = 8
# The sample rates by index (ISO/IEC 14496-3 1.6.3.4).
RATES = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350]
# Band counts: which edges serve which rate indices.
LONG_FOR = {41: (0, 1), 47: None, 49: (3, 4), 51: (5,), 43: (8, 9, 10), 40: (11, 12)}
SHORT_FOR = {12: (0, 1, 2), 14: (3, 4, 5)}


def kraft(bits):
    return sum(Fraction(1, 1 << int(b)) for b in bits)


from fractions import Fraction  # noqa: E402


def prefix_free(codes, bits):
    words = sorted(format(int(c), f"0{int(l)}b") for c, l in zip(codes, bits))
    return len(set(words)) == len(words) and all(
        not words[i + 1].startswith(words[i]) for i in range(len(words) - 1)
    )


def find_books(raw):
    """The eleven spectral codebooks and the scale factor book: (codes,
    bits) each, found by shape."""
    from numpy.lib.stride_tricks import sliding_window_view as swv

    b = np.frombuffer(raw, dtype=np.uint8)
    ok = (b >= 1) & (b <= 19)
    w = np.where(ok, 1 << (19 - b.astype(np.int64)), 0)
    cw = np.concatenate([[0], np.cumsum(w)])
    co = np.concatenate([[0], np.cumsum(ok.astype(np.int64))])
    found = {}
    for n, width in ((81, 2), (64, 2), (169, 2), (289, 2), (121, 4)):
        s = cw[n:] - cw[:-n]
        c = co[n:] - co[:-n]
        for h in np.nonzero((s == 1 << 19) & (c == n))[0]:
            bits = b[h : h + n]
            if len(set(bits.tolist())) < 3:
                continue
            lim = 1 << bits.astype(np.int64)
            lo = max(0, h - 4096)
            lo -= lo % width
            end = min(len(b), h + 4096)
            end -= (end - lo) % width
            dt = np.uint16 if width == 2 else np.uint32
            win = swv(np.frombuffer(raw[lo:end], dtype=dt), n)
            for g in np.nonzero((win < lim).all(axis=1))[0]:
                if prefix_free(win[g], bits):
                    found.setdefault(n, []).append((int(h), win[g].tolist(), bits.tolist()))
    # The AAC block: the 121's neighbours within 8 KB, in address order
    # 289, 169 x2, 64 x2, 81 x6 (the compiler laid codebook 11 first).
    (sf_at, sf_codes, sf_bits), = [x for x in found[121] if any(abs(x[0] - y[0]) < 8192 for y in found[289])]
    near = lambda n: sorted((x for x in found[n] if abs(x[0] - sf_at) < 8192), key=lambda x: x[0])
    b11, b9_10, b7_8, b1_6 = near(289), near(169), near(64), near(81)
    if (len(b11), len(b9_10), len(b7_8), len(b1_6)) != (1, 2, 2, 6):
        raise SystemExit("the codebooks aren't laid out as expected")
    order = list(reversed(b1_6)) + list(reversed(b7_8)) + list(reversed(b9_10)) + b11
    books = [(codes, bits) for _, codes, bits in order]
    for k, ((codes, bits), (n, dim, unsigned, lav)) in enumerate(zip(books, BOOKS)):
        if len(codes) != n or kraft(bits) != 1 or not prefix_free(codes, bits):
            raise SystemExit(f"codebook {k + 1} isn't a complete prefix code of {n}")
    if kraft(sf_bits) != 1 or not prefix_free(sf_codes, sf_bits):
        raise SystemExit("the scale factor codebook isn't a complete prefix code")
    # Codebook 1's first words as the standard prints them (a check of the
    # order found, not a source).
    if books[0][0][:4] != [0x7F8, 0x1F1, 0x7FD, 0x3F5]:
        raise SystemExit("codebook 1 isn't first")
    # Codebook 3's and 7's (0, 0, ...) is their one-bit word.
    if books[2][1][0] != 1 or books[6][1][0] != 1:
        raise SystemExit("the unsigned books aren't where expected")
    return books, (sf_codes, sf_bits), sf_at


def find_bands(raw, near):
    u = np.frombuffer(raw[near - 0x40000 : near + 0x40000], dtype=np.uint16)
    longs, shorts = {}, {}
    for i in np.nonzero(u == 0)[0]:
        for end, counts, into in ((1024, LONG_FOR, longs), (128, (12, 14, 15), shorts)):
            for nb in counts:
                a = u[i : i + nb + 1]
                if len(a) == nb + 1 and a[-1] == end and np.all(np.diff(a.astype(int)) > 0) and np.all(a % 4 == 0):
                    into.setdefault(nb, [])
                    t = a.tolist()
                    if t not in into[nb]:
                        into[nb].append(t)
    # Two long layouts of 47 bands: 64 kHz's ends in 40-wide bands, 24 kHz's
    # in 64-wide; three short ones of 15: 24 kHz's has 64 at band 11,
    # 16 kHz's 60, 8 kHz's 60 after 52.
    l47 = longs.pop(47)
    l64 = [t for t in l47 if t[-1] - t[-2] == 40]
    l24 = [t for t in l47 if t[-1] - t[-2] == 64]
    s15 = shorts.pop(15)
    s24 = [t for t in s15 if t[11] == 64]
    s16 = [t for t in s15 if t[9] == 40]
    s8 = [t for t in s15 if t[9] == 44 and t[11] == 60]
    for name, got in (("64 kHz long", l64), ("24 kHz long", l24), ("24 kHz short", s24), ("16 kHz short", s16), ("8 kHz short", s8)):
        if len(got) != 1:
            raise SystemExit(f"{name}: {len(got)} candidates")
    long_by = [None] * 13
    short_by = [None] * 13
    for nb, rates in LONG_FOR.items():
        if rates is None:
            continue
        (t,) = longs[nb]
        for r in rates:
            long_by[r] = t
    long_by[2] = l64[0]
    long_by[6] = long_by[7] = l24[0]
    for nb, rates in SHORT_FOR.items():
        (t,) = shorts[nb]
        for r in rates:
            short_by[r] = t
    short_by[6] = short_by[7] = s24[0]
    short_by[8] = short_by[9] = short_by[10] = s16[0]
    short_by[11] = short_by[12] = s8[0]
    # The 48 kHz long layout as the standard prints it (a check).
    if long_by[3][:12] != [0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48] or long_by[3][-2:] != [928, 1024]:
        raise SystemExit("48 kHz's long layout isn't the standard's")
    return long_by, short_by


def find_tns(raw):
    lo = bytes([31, 31, 34, 40, 42, 51, 46, 46, 42, 42, 42, 39, 39])
    sh = bytes([9, 9, 10, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14])
    if raw.count(lo) < 1 or raw.count(sh) < 1:
        raise SystemExit("TNS's top bands aren't in ffmpeg.exe")
    return list(lo), list(sh)


def symbols(n, dim, unsigned, lav):
    """Each index's values, as the standard numbers them."""
    out = []
    mod = lav + 1 if unsigned else 2 * lav + 1
    off = 0 if unsigned else lav
    for i in range(n):
        v, k = [], i
        for _ in range(dim):
            v.append(k % mod - off)
            k //= mod
        out.append(list(reversed(v)))
    return out


def lookup(codes, bits):
    """First level of FIRST bits and links below, as u16 entries."""
    table = []

    def build(entries, width, depth):
        at = len(table)
        table.extend([0] * (1 << width))
        subs = {}
        for sym, (code, length) in entries:
            if length <= width:
                pad = width - length
                for f in range(1 << pad):
                    table[at + ((code << pad) | f)] = (length << 10) | sym
            else:
                top = code >> (length - width)
                subs.setdefault(top, []).append((sym, (code & ((1 << (length - width)) - 1), length - width)))
        for top, sub in subs.items():
            need = max(l for _, (_, l) in sub)
            wsub = min(need, FIRST)
            link_at = build(sub, wsub, depth + 1)
            off = link_at - at
            if off >= 1 << 11 or wsub >= 16:
                raise SystemExit("a link doesn't fit")
            table[at + top] = 0x8000 | (wsub << 11) | off
        return at

    build(list(enumerate(zip(codes, bits))), FIRST, 0)
    if any(e == 0 for e in table[: 1 << FIRST]) and kraft(bits) == 1:
        # every first-level entry is a leaf or a link in a complete code
        raise SystemExit("a hole in a complete code's table")
    return table


def kbd(n, alpha):
    """The rising half of a Kaiser-Bessel-derived window of length n."""
    half = n // 2
    w = np.kaiser(half + 1, math.pi * alpha)
    c = np.cumsum(w)
    return np.sqrt(c[:half] / c[half])


def q31(x):
    return [max(-(1 << 31), min((1 << 31) - 1, int(round(v * (1 << 31))))) for v in x]


def rs_array(name, ty, vals, per=12, doc=None):
    lines = []
    if doc:
        lines += [f"/// {d}" for d in doc]
    lines.append(f"pub static {name}: [{ty}; {len(vals)}] = [")
    for i in range(0, len(vals), per):
        lines.append("    " + ", ".join(str(v) for v in vals[i : i + per]) + ",")
    lines.append("];")
    return "\n".join(lines)


def main():
    raw = FFMPEG.read_bytes()
    books, sf, sf_at = find_books(raw)
    long_by, short_by = find_bands(raw, sf_at)
    tns_long, tns_short = find_tns(raw)
    parts = [
        "//! AAC-LC's tables (generated by tools/music/gen_aac.py; do not edit).",
        "//! The standard's codebooks and band layouts read from the installed",
        "//! FFmpeg and proven (complete prefix codes, edges rising to the frame);",
        "//! the windows, twiddles and powers computed offline.",
        "",
        "#![allow(clippy::unreadable_literal)]",
        "",
    ]
    # Codebooks.
    offs, flat = [], []
    for k, ((codes, bits), (n, dim, unsigned, lav)) in enumerate(zip(books, BOOKS)):
        t = lookup(codes, bits)
        offs.append(len(flat))
        flat.extend(t)
    offs.append(len(flat))
    # Each index's values unpacked offline (the XScale has no divide): a
    # 4-value book's four as signed nibbles, high first; a pair's as two
    # signed bytes, the first high.
    vals, val_at = [], []
    for (n, dim, unsigned, lav) in BOOKS:
        val_at.append(len(vals))
        for v in symbols(n, dim, unsigned, lav):
            if dim == 4:
                vals.append(sum((x & 15) << (12 - 4 * i) for i, x in enumerate(v)))
            else:
                vals.append(((v[0] & 255) << 8) | (v[1] & 255))
    sft = lookup(*sf)
    parts.append(rs_array("BOOKS", "u16", flat, 16, ["The eleven spectral codebooks' lookups, one after another (`BOOK_AT`)."]))
    parts.append(rs_array("BOOK_AT", "u16", offs, 12, ["Each spectral codebook's start in `BOOKS`, and the end."]))
    parts.append(rs_array("BOOK_VALUES", "u16", vals, 16, ["Each spectral index's values: four signed nibbles (books 1-4, the first high) or two signed bytes (books 5-11)."]))
    parts.append(rs_array("BOOK_VALUES_AT", "u16", val_at, 11, ["Each book's start in `BOOK_VALUES`."]))
    parts.append(rs_array("SF_BOOK", "u16", sft, 16, ["The scale factor codebook's lookup (its symbols 0..=120, the step plus 60)."]))
    # Bands.
    lo_flat, lo_at, sh_flat, sh_at = [], [], [], []
    seen_l, seen_s = {}, {}
    for r in range(13):
        t = tuple(long_by[r])
        if t not in seen_l:
            seen_l[t] = len(lo_flat)
            lo_flat.extend(t)
        lo_at.append(seen_l[t])
        t = tuple(short_by[r])
        if t not in seen_s:
            seen_s[t] = len(sh_flat)
            sh_flat.extend(t)
        sh_at.append(seen_s[t])
    parts.append(rs_array("LONG_EDGES", "u16", lo_flat, 16, ["The long window's band edges, the layouts one after another."]))
    parts.append(rs_array("LONG_AT", "(u16, u8)", [f"({lo_at[r]}, {len(long_by[r]) - 1})" for r in range(13)], 4, ["Each rate index's long layout: its start in `LONG_EDGES` and its bands."]))
    parts.append(rs_array("SHORT_EDGES", "u8", sh_flat, 16, ["The short windows' band edges, the layouts one after another."]))
    parts.append(rs_array("SHORT_AT", "(u8, u8)", [f"({sh_at[r]}, {len(short_by[r]) - 1})" for r in range(13)], 4, ["Each rate index's short layout: its start in `SHORT_EDGES` and its bands."]))
    parts.append(rs_array("TNS_TOP_LONG", "u8", tns_long, 13, ["TNS's top band per rate index, long windows (the LC profile's)."]))
    parts.append(rs_array("TNS_TOP_SHORT", "u8", tns_short, 13, ["TNS's top band per rate index, short windows."]))
    # Windows, Q31: the rising halves.
    sine_l = [math.sin(math.pi / 2048 * (n + 0.5)) for n in range(1024)]
    sine_s = [math.sin(math.pi / 256 * (n + 0.5)) for n in range(128)]
    kbd_l, kbd_s = kbd(2048, 4), kbd(256, 6)
    parts.append(rs_array("SINE_LONG", "i32", q31(sine_l), 8, ["The sine window's rising half, long (Q31)."]))
    parts.append(rs_array("SINE_SHORT", "i32", q31(sine_s), 8, ["The sine window's rising half, short (Q31)."]))
    parts.append(rs_array("KBD_LONG", "i32", q31(kbd_l), 8, ["The Kaiser-Bessel-derived window's rising half, long, alpha 4 (Q31)."]))
    parts.append(rs_array("KBD_SHORT", "i32", q31(kbd_s), 8, ["The Kaiser-Bessel-derived window's rising half, short, alpha 6 (Q31)."]))
    # IMDCT twiddles: exp(-i 2 pi (k + 1/8) / N) for k < N/4, and the FFT's
    # exp(-i 2 pi k / M) for k < M/2 (M = N/4).
    for name, n in (("LONG", 2048), ("SHORT", 256)):
        tw = [math.cos(2 * math.pi * (k + 0.125) / n) for k in range(n // 4)] + [-math.sin(2 * math.pi * (k + 0.125) / n) for k in range(n // 4)]
        parts.append(rs_array(f"TWIDDLE_{name}", "i32", q31(tw), 8, [f"The IMDCT's pre and post twiddle for N = {n}: cos then -sin of 2 pi (k + 1/8) / N (Q31)."]))
    m = 512
    fft = [math.cos(2 * math.pi * k / m) for k in range(m // 2)] + [-math.sin(2 * math.pi * k / m) for k in range(m // 2)]
    parts.append(rs_array("FFT_ROOTS", "i32", q31(fft), 8, ["The 512-point FFT's roots: cos then -sin of 2 pi k / 512 (Q31); the 64-point's are every eighth."]))
    # x^(4/3) for 0..=1024 in Q13 (larger by 16 x (x / 8)^(4/3), interpolated:
    # 16 x 1,024's still fits 31 bits), and 2^(k/4) in Q30. Q8 was first: 2's
    # value off by a part in 10,000, heard as -70 dB of error on loud noise
    # against FFmpeg's decode.
    pow43 = [int(round(x ** (4 / 3) * 8192)) for x in range(1025)]
    assert 16 * pow43[1024] < 1 << 31
    parts.append(rs_array("POW43", "u32", pow43, 10, ["x^(4/3) for x up to 1,024, Q13."]))
    parts.append(rs_array("POW2_QUARTER", "u32", [int(round(2 ** (k / 4) * (1 << 30))) for k in range(4)], 4, ["2^(k/4), Q30."]))
    # TNS's coefficients: sin of the dequantized index, 3 and 4 bits (Q31).
    for res in (3, 4):
        iq = ((1 << (res - 1)) - 0.5) / (math.pi / 2)
        iqm = ((1 << (res - 1)) + 0.5) / (math.pi / 2)
        vals = []
        for c in range(1 << res):
            s = c - (1 << res) if c >= 1 << (res - 1) else c
            vals.append(math.sin(s / iq) if s >= 0 else math.sin(s / iqm))
        parts.append(rs_array(f"TNS_COEF_{res}", "i32", q31(vals), 8, [f"TNS's reflection coefficients for {res}-bit indices (two's complement order), Q31."]))
    text = "\n\n".join(parts) + "\n"
    if "--check" in sys.argv:
        if OUT.read_text(encoding="utf-8") != text:
            raise SystemExit(f"{OUT} differs from what the tables give")
        print("tables.rs matches")
        return
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"wrote {OUT} ({len(flat)} spectral entries, {len(sft)} scale factor entries)")


if __name__ == "__main__":
    main()
