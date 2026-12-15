"""SBC's 80-tap prototype filter (8 subbands), measured rather than copied.

Writes SBC frames that each carry one full-scale subband sample, decodes
them with an independent decoder (ffmpeg's), and fits the prototype by
least squares against the specification's synthesis structure (the
prototype is the only unknown, and the output is linear in it). The
fitted taps are printed in natural order, scaled so the largest is 1, and
compared with Windows Mobile's own table (`sbc.dll`, ROM a08, Q19 shorts
in its encoder's order) as a second, independent source: the multiset of
magnitudes must agree.

With `--bands=4` it measures the 4-subband prototype (40 taps) the same
way, for rp-sbc's decoder (an A2DP sink must play 4 subbands).

Usage: python -I tools/sbc/probe.py <ffmpeg> [<sbc.dll>] [--bands=4]
"""

import math
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

M = 4 if "--bands=4" in sys.argv else 8  # subbands
ARGS = [a for a in sys.argv[1:] if not a.startswith("--")]
BLOCKS = 4
BITPOOL = 64   # 8 bits a subband with SNR allocation and equal scale factors
SF = 13        # scale factor: samples up to 2^14
REPS = 4       # impulses a subband, each at another block (averages the rounding)
FRAMES = 4 * M * REPS + 4


class Bits:
    def __init__(self):
        self.out = bytearray()
        self.acc = 0
        self.n = 0

    def put(self, v, width):
        for i in range(width - 1, -1, -1):
            self.acc = (self.acc << 1) | ((v >> i) & 1)
            self.n += 1
            if self.n == 8:
                self.out.append(self.acc)
                self.acc = 0
                self.n = 0

    def done(self):
        while self.n:
            self.put(0, 1)
        return bytes(self.out)


def crc8(bits):
    """SBC's CRC (x^8 + x^4 + x^3 + x^2 + 1, initial 0x0F) over a list of
    bits."""
    c = 0x0F
    for b in bits:
        top = (c >> 7) & 1
        c = (c << 1) & 0xFF
        if top ^ b:
            c ^= 0x1D
    return c


def allocation(scale, bitpool):
    """The specification's bit allocation (SNR, mono)."""
    need = list(scale)
    bitslice = max(need) + 1
    bitcount = slicecount = 0
    while True:
        bitslice -= 1
        bitcount += slicecount
        slicecount = 0
        for n in need:
            if bitslice + 1 < n < bitslice + 16:
                slicecount += 1
            elif n == bitslice + 1:
                slicecount += 2
        if bitcount + slicecount >= bitpool:
            break
    if bitcount + slicecount == bitpool:
        bitcount += slicecount
        bitslice -= 1
    bits = [0 if n < bitslice + 2 else min(n - bitslice, 16) for n in need]
    sb = 0
    while bitcount < bitpool and sb < M:
        if 2 <= bits[sb] < 16:
            bits[sb] += 1
            bitcount += 1
        elif need[sb] == bitslice + 1 and bitpool > bitcount + 1:
            bits[sb] = 2
            bitcount += 2
        sb += 1
    sb = 0
    while bitcount < bitpool and sb < M:
        if bits[sb] < 16:
            bits[sb] += 1
            bitcount += 1
        sb += 1
    return bits


def frame(levels_of):
    """One mono frame, 44.1 kHz, BLOCKS blocks, 8 subbands, SNR; every
    scale factor SF; `levels_of(blk, sb, levels)` gives each quantized
    sample."""
    scale = [SF] * M
    bits = allocation(scale, BITPOOL)
    hdr = (2 << 6) | ({4: 0, 8: 1, 12: 2, 16: 3}[BLOCKS] << 4) | (0 << 2) | (1 << 1) | (1 if M == 8 else 0)
    crc_bits = []
    for byte in (hdr, BITPOOL):
        crc_bits += [(byte >> i) & 1 for i in range(7, -1, -1)]
    for s in scale:
        crc_bits += [(s >> i) & 1 for i in range(3, -1, -1)]
    w = Bits()
    w.put(0x9C, 8)
    w.put(hdr, 8)
    w.put(BITPOOL, 8)
    w.put(crc8(crc_bits), 8)
    for s in scale:
        w.put(s, 4)
    for blk in range(BLOCKS):
        for sb in range(M):
            if bits[sb]:
                levels = (1 << bits[sb]) - 1
                w.put(levels_of(blk, sb, levels), bits[sb])
    return w.done(), bits


def synth(subband_samples, proto):
    """The specification's synthesis: `subband_samples[t][k]` (blocks in
    time order) through prototype `proto` (80 taps); the output."""
    N = [[math.cos((i + 0.5) * (k + M / 2) * math.pi / M) for i in range(M)] for k in range(2 * M)]
    V = [0.0] * (20 * M)
    out = []
    for S in subband_samples:
        V = [0.0] * (2 * M) + V[: 18 * M]
        for k in range(2 * M):
            V[k] = sum(N[k][i] * S[i] for i in range(M))
        U = [0.0] * (10 * M)
        for i in range(5):
            for j in range(M):
                U[i * 2 * M + j] = V[i * 4 * M + j]
                U[i * 2 * M + M + j] = V[i * 4 * M + 3 * M + j]
        W = [U[i] * proto[i] for i in range(10 * M)]
        out += [sum(W[j + M * i] for i in range(10)) for j in range(M)]
    return out


def main():
    ffmpeg = ARGS[0]
    # One stream: a full-scale sample in each subband in turn, 8 frames
    # apart (well past the filter's 80 samples), the rest silence.
    stream = bytearray()
    samples = []  # the dequantized subband samples, as the decoder sees them
    starts = {}
    for f in range(FRAMES):
        n_imp = f // 4
        k = n_imp % M if f % 4 == 0 and n_imp < M * REPS else None
        at = (n_imp // M) % BLOCKS
        if k is not None:
            starts[k] = f

        def q(blk, sb, levels, k=k, at=at):
            return levels - 1 if (k is not None and blk == at and sb == k) else (levels - 1) // 2

        data, bits = frame(q)
        stream += data
        for blk in range(BLOCKS):
            S = []
            for sb in range(M):
                levels = (1 << bits[sb]) - 1
                v = q(blk, sb, levels)
                S.append((2 ** (SF + 1)) * ((2 * v + 1) / levels - 1))
            samples.append(S)
    with tempfile.TemporaryDirectory() as d:
        src = Path(d) / "probe.sbc"
        dst = Path(d) / "probe.raw"
        src.write_bytes(stream)
        subprocess.run(
            [ffmpeg, "-hide_banner", "-loglevel", "error", "-f", "sbc", "-i", str(src),
             "-f", "s16le", "-ac", "1", str(dst)],
            check=True,
        )
        raw = dst.read_bytes()
    got = np.array(struct.unpack(f"<{len(raw) // 2}h", raw), dtype=float)
    n = len(samples) * M
    if len(got) != n:
        print(f"ffmpeg gave {len(got)} samples, {n} expected")
        got = got[:n]
    # The output is linear in the prototype: one column a tap.
    A = np.zeros((n, 10 * M))
    for t in range(10 * M):
        e = [0.0] * (10 * M)
        e[t] = 1.0
        A[:, t] = synth(samples, e)
    # (8 subbands) Taps 4, 20, 36, 52 and 68 meet a cosine that is zero for every
    # subband: unidentifiable here, taken from the filter's symmetry
    # (p[i] = p[80 - i]).
    blind = [i for i in range(10 * M) if np.max(np.abs(A[:, i])) < 1e-6 * np.max(np.abs(A))]
    proto, res, *_ = np.linalg.lstsq(A, got, rcond=None)
    for i in blind:
        proto[i] = proto[(10 * M - i) % (10 * M)]
    print(f"taps unseen, filled by symmetry: {blind}")
    asym = max(abs(abs(proto[i]) - abs(proto[10 * M - i])) for i in range(1, 10 * M) if i not in blind and 10 * M - i not in blind)
    print(f"symmetry of the fit: worst ||p[i]| - |p[{10 * M}-i]|| {asym:.2e} of the peak {np.max(np.abs(proto)):.2f}")
    fit = A @ proto
    err = np.sqrt(np.mean((fit - got) ** 2))
    print(f"fit: rms error {err:.3f} of output peak {np.max(np.abs(got)):.0f}")
    if True:
        # rp-sbc's decoder multiplies Q4 matrix outputs by the window and
        # shifts right 18, negated (decode.rs): the fitted taps are output
        # per unit of V, so its window is -2^14 times them
        q = [round(-v * 2**14) for v in proto]
        print(f"rp-sbc decoder window, {M} subbands ({10 * M} taps):")
        for i in range(0, 10 * M, 10):
            print("    " + ", ".join(str(v) for v in q[i:i + 10]) + ",")
        if M == 4:
            return
    # The specification's scale: tap 8 is 2.01182542e-3 (Windows Mobile's
    # table has it as 1055 in Q19, 2.0122e-3), its sign tap 1's.
    proto = proto * (2.01182542e-3 / proto[8])
    print("prototype, natural order, the specification's scale:")
    for i in range(0, 80, 8):
        print("  " + ", ".join(f"{v:+.8f}" for v in proto[i:i + 8]))
    if len(ARGS) > 1:
        dll = Path(ARGS[1]).read_bytes()
        # Its encoder keeps the small taps in Q19 and the rest in Q15, in
        # its own order: each tap's magnitude must be one of its entries
        # at one of the two scales.
        wm = [abs(struct.unpack_from("<h", dll, 0x57E + 2 * i)[0]) for i in range(80)]
        worst = 0.0
        for i, v in enumerate(proto):
            best = min(min(abs(abs(v) * 2**19 - w), abs(abs(v) * 2**15 - w)) for w in wm)
            worst = max(worst, best)
        print(f"every tap against Windows Mobile's table (Q19 or Q15): worst difference {worst:.2f} units")
    q = [round(v * 2**17) for v in proto]
    print("Q17, for rp-sbc:")
    for i in range(0, 80, 10):
        print("    " + ", ".join(str(v) for v in q[i:i + 10]) + ",")


if __name__ == "__main__":
    main()
