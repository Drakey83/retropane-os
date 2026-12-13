"""HE-AAC's SBR tables for rp-aac (C120): kernel/aac/src/sbr_tables.rs.

- The ten Huffman tables of ISO 14496-3's SBR (Tables 4.A.x: the
  envelope's and noise floor's codes in time and in frequency, level and
  balance, 1.5 and 3 dB), as (symbol, length) pairs in canonical order
  (the order FFmpeg's aacsbr_common.c lists them, each code the next
  integer at its length), checked to be complete prefix codes. Decoded by
  first-code-per-length: no tree, no lookup tables (a few hundred bytes).
- The QMF banks' 640-tap prototype window and the 512 complex noise
  values (Tables 4.A.89 and 4.A.90), read out of FFmpeg's own build as the
  float32 arrays its decoder runs on (the decoder we test against), checked
  against the standard's values as published (the window's first and
  middle taps, its mirror symmetry with the two negated taps, and the noise
  table's first entries), and written in Q31.

Usage: python -I tools/music/gen_sbr.py
"""

import math
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

# name, value offset (the delta is symbol - offset), (symbol:length ...)
HUFFMAN = [
    ("T_ENV_15", 60, "60:2,59:2,61:3,58:3,62:4,57:4,63:5,56:5,64:6,55:6,65:7,54:7,66:8,53:8,67:9,52:9,51:10,68:10,50:11,69:12,49:12,70:13,48:13,47:13,71:14,46:14,72:14,45:14,44:15,73:15,41:16,42:16,43:16,74:16,36:16,40:16,76:16,34:17,39:17,75:17,37:17,35:18,38:18,0:18,1:18,2:18,3:18,4:18,5:18,6:19,7:19,8:19,9:19,10:19,11:19,12:19,13:19,14:19,15:19,16:19,17:19,18:19,19:19,20:19,21:19,22:19,23:19,24:19,25:19,26:19,27:19,28:19,29:19,30:19,31:19,32:19,33:19,77:19,78:19,79:19,80:19,81:19,82:19,83:19,84:19,85:19,86:19,87:19,88:19,89:19,90:19,91:19,92:19,93:19,94:19,95:19,96:19,97:19,98:19,99:19,100:19,101:19,102:19,103:19,104:19,105:19,106:19,107:19,108:19,109:19,110:19,111:19,112:19,113:19,114:19,115:19,116:19,117:19,118:19,119:19,120:19"),
    ("F_ENV_15", 60, "60:2,59:2,61:3,58:3,57:4,62:4,56:5,63:5,55:6,64:6,54:7,65:8,53:8,66:8,52:9,67:9,51:9,68:10,50:10,69:11,49:11,70:11,71:11,48:12,72:12,47:12,73:12,74:13,46:13,45:13,75:13,76:14,77:14,44:14,43:15,42:15,41:16,78:16,79:16,40:16,39:16,80:17,81:17,36:17,37:17,38:17,34:17,32:18,82:18,83:18,85:18,19:18,35:18,86:18,87:18,30:18,33:18,84:18,88:18,104:18,9:19,14:19,16:19,17:19,23:19,27:19,29:19,31:19,90:19,97:19,102:19,107:19,108:19,0:19,1:19,2:20,3:20,4:20,5:20,6:20,7:20,8:20,10:20,11:20,12:20,13:20,15:20,18:20,20:20,21:20,22:20,24:20,25:20,26:20,28:20,89:20,91:20,92:20,93:20,94:20,95:20,96:20,98:20,99:20,100:20,101:20,103:20,105:20,106:20,109:20,110:20,111:20,112:20,113:20,114:20,115:20,116:20,117:20,118:20,119:20,120:20"),
    ("T_BAL_15", 24, "24:1,25:2,23:3,26:4,22:5,27:6,21:7,28:8,20:9,19:11,29:11,18:12,30:12,31:15,17:16,32:16,0:16,1:16,2:16,3:16,4:16,5:16,6:16,7:16,8:16,9:16,10:16,11:16,12:16,13:16,14:16,15:16,16:16,33:16,34:16,35:16,36:16,37:16,38:16,39:17,40:17,41:17,42:17,43:17,44:17,45:17,46:17,47:17,48:17"),
    ("F_BAL_15", 24, "24:1,23:2,25:3,22:4,26:5,27:6,21:7,20:8,28:9,19:11,29:11,18:11,30:12,17:14,31:15,32:16,15:16,16:17,0:18,1:18,2:18,3:18,4:18,5:18,6:18,7:18,8:18,9:18,10:18,11:18,12:18,13:18,14:18,33:18,34:18,35:18,36:18,37:18,38:18,39:18,40:18,41:18,42:18,43:18,44:18,45:18,46:18,47:19,48:19"),
    ("T_ENV_30", 31, "31:1,30:2,32:3,29:4,33:5,28:6,34:7,27:8,35:9,26:11,36:11,25:12,24:13,37:13,23:14,38:14,22:14,21:14,39:14,40:15,41:16,18:16,20:16,19:16,17:17,42:17,43:18,0:18,1:18,2:19,3:19,4:19,5:19,6:19,7:19,8:19,9:19,10:19,11:19,12:19,13:19,14:19,15:19,16:19,44:19,45:19,46:19,47:19,48:19,49:19,50:19,51:19,52:19,53:19,54:19,55:19,56:19,57:19,58:19,59:19,60:19,61:19,62:19"),
    ("F_ENV_30", 31, "31:1,30:2,32:3,29:4,33:5,28:6,34:8,27:8,35:9,26:9,36:10,25:10,37:11,24:11,38:12,23:12,39:13,40:14,22:14,21:15,41:15,42:15,20:16,19:16,43:16,44:16,18:17,16:17,45:17,46:17,17:18,49:18,13:18,7:18,12:18,47:18,48:18,9:19,10:19,15:19,51:19,52:19,53:19,56:19,8:19,11:19,55:19,0:20,1:20,2:20,3:20,4:20,5:20,6:20,14:20,50:20,54:20,57:20,58:20,59:20,60:20,61:20,62:20"),
    ("T_BAL_30", 12, "12:1,13:2,11:3,10:4,14:5,15:6,9:7,8:8,16:9,7:12,0:13,1:13,2:13,3:13,4:13,5:13,6:13,17:13,18:13,19:13,20:13,21:13,22:13,23:14,24:14"),
    ("F_BAL_30", 12, "12:1,11:2,13:3,10:4,14:5,15:6,9:7,8:8,16:9,7:11,17:12,18:13,0:13,1:13,2:13,3:13,4:13,5:14,6:14,19:14,20:14,21:14,22:14,23:14,24:14"),
    ("T_NOISE_30", 31, "31:1,32:2,30:3,29:4,33:5,28:6,34:8,27:8,35:10,26:11,36:13,42:13,0:13,1:13,2:13,3:13,4:13,5:13,6:13,7:13,8:13,9:13,10:13,11:13,12:13,13:13,14:13,15:13,16:13,17:13,18:13,19:13,20:13,21:13,22:13,23:13,24:13,25:13,37:13,38:13,39:13,40:13,41:13,43:13,44:13,45:13,46:13,47:13,48:13,49:13,50:13,51:13,52:13,53:13,54:13,55:13,56:13,57:13,58:13,59:13,60:13,61:14,62:14"),
    ("T_NOISE_BAL_30", 12, "12:1,11:2,13:3,10:5,14:6,0:8,1:8,2:8,3:8,4:8,5:8,6:8,7:8,8:8,9:8,15:8,16:8,17:8,18:8,19:8,20:8,21:8,22:8,23:8,24:8"),
]
COUNTS = [121, 121, 49, 49, 63, 63, 25, 25, 63, 25]
MAXLEN = 20


def huffman():
    out = []
    for (name, off, s), want in zip(HUFFMAN, COUNTS):
        pairs = [tuple(map(int, p.split(":"))) for p in s.split(",")]
        assert len(pairs) == want, name
        assert sorted(v for v, _ in pairs) == list(range(want)), name
        lens = [l for _, l in pairs]
        assert lens == sorted(lens), name
        # Kraft: a complete prefix code
        assert sum(2.0 ** -l for l in lens) == 1.0, name
        counts = [0] * (MAXLEN + 1)
        for l in lens:
            counts[l] += 1
        syms = [v - off for v, _ in pairs]
        out.append((name, counts, syms))
    return out


def ffmpeg_floats(first, n):
    b = FFMPEG.read_bytes()
    pat = b"".join(struct.pack("<f", v) for v in first)
    at = b.find(pat)
    assert at >= 0, first
    return list(struct.unpack_from(f"<{n}f", b, at))


def q31(v):
    return max(-(2**31) + 1, min(2**31 - 1, round(v * 2**31)))


def main():
    win = ffmpeg_floats([0.0, -0.0005525286, -0.0005617692, -0.0004947518], 640)
    # the standard's taps as published, and the table's mirror (the two
    # taps at 384 and 512 negated)
    for i, v in [(0, 0.0), (1, -0.0005525286), (128, 0.0132718220), (320, 0.8537385600), (639, -0.0005525286)]:
        assert abs(win[i] - v) < 1e-7, (i, win[i], v)  # float32
    for i in range(1, 320):
        s = -1 if 640 - i in (384, 512) else 1
        assert win[640 - i] == s * win[i], i
    noise = ffmpeg_floats([-0.99948153278296, -0.59483417516607, 0.97113454393991, -0.67528515225647], 1024)
    for i, (re, im) in enumerate([(-0.99948153278296, -0.59483417516607), (0.97113454393991, -0.67528515225647),
                                  (0.14130051758487, -0.95090983575689), (-0.47005496701697, -0.37340549728647),
                                  (0.80705063769351, 0.29653668284408)]):
        assert abs(noise[2 * i] - re) < 1e-7 and abs(noise[2 * i + 1] - im) < 1e-7, i
    # the analysis bank's gain on a full-scale tone (the standard's sum in
    # f64): what rp-aac's QMF domain must hold
    peak = 0.0
    x = [0.0] * 320
    for slot in range(64):
        new = [32767 * math.sin(2 * math.pi * 0.0731 * (slot * 32 + j)) for j in range(32)]
        x = list(reversed(new)) + x[:288]
        u = [sum(x[n + 64 * j] * win[2 * (n + 64 * j)] for j in range(5)) for n in range(64)]
        for k in range(32):
            re = sum(u[n] * 2 * math.cos(math.pi * (k + 0.5) * (2 * n - 0.5) / 64) for n in range(64))
            im = sum(u[n] * 2 * math.sin(math.pi * (k + 0.5) * (2 * n - 0.5) / 64) for n in range(64))
            peak = max(peak, math.hypot(re, im))
    print(f"analysis: a full-scale tone's largest subband value {peak:.0f} (2^{math.log2(peak):.2f})")

    lines = [
        "// Made by tools/music/gen_sbr.py: do not edit.",
        "// HE-AAC's SBR tables (ISO 14496-3 Tables 4.A.x, 4.A.89, 4.A.90).",
        "",
        f"pub const MAXLEN: usize = {MAXLEN};",
        "",
        "/// Huffman tables: codes per length (1 to MAXLEN), then the values in",
        "/// canonical order (each the delta it codes).",
        "pub struct Book {",
        "    pub counts: [u8; MAXLEN + 1],",
        "    pub syms: &'static [i8],",
        "}",
        "",
    ]
    for name, counts, syms in huffman():
        lines.append(f"pub const {name}: Book = Book {{")
        lines.append(f"    counts: {counts},")
        lines.append(f"    syms: &{syms},")
        lines.append("};")
    lines.append("")
    lines.append("/// The QMF prototype window c(n), n below 640, Q31.")
    lines.append("pub const WINDOW: [i32; 640] = [")
    for i in range(0, 640, 8):
        lines.append("    " + ", ".join(str(q31(v)) for v in win[i:i + 8]) + ",")
    lines.append("];")
    lines.append("")
    lines.append("/// The noise table V(n), n below 512: re, im, Q31.")
    lines.append("pub const NOISE: [[i32; 2]; 512] = [")
    for i in range(0, 512, 4):
        lines.append("    " + " ".join(f"[{q31(noise[2 * j])}, {q31(noise[2 * j + 1])}]," for j in range(i, i + 4)))
    lines.append("];")
    out = ROOT / "kernel/aac/src/sbr_tables.rs"
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    print(f"{out.relative_to(ROOT)} written")


if __name__ == "__main__":
    main()
