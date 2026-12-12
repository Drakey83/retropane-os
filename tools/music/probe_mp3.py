"""MP3 (MPEG-1 Layer III) decoding measured from Windows' own decoder.

R708 step 4 (docs/research/music-player.md): our decoder's tables are
measured, not typed from memory, as tools/sbc/probe.py measured SBC's
prototype. This script writes MP3 frames by hand (MPEG-1, 44.1 kHz, mono,
320 kbit/s, long blocks, no scale factors), each granule carrying chosen
+-1 values on chosen frequency lines through the count1 region (its table
B, a fixed four-bit code: no Huffman table needed), decodes the file with
Media Foundation (tools/music/mfdecode.ps1, float PCM) and reads back what
Windows' decoder made of them.

Step `where`: one value on one line, the output's place and size: the
first check that the frames are read as written.

Usage: python -I tools/music/probe_mp3.py where <out-dir>
"""

import subprocess
import sys
from pathlib import Path

import numpy as np

RATE = 44100
BITRATE = 320_000
FRAME_BYTES = 144 * BITRATE // RATE      # 1044 (no padding)
GRANULE = 576
ROOT = Path(__file__).resolve().parents[2]


class Bits:
    def __init__(self):
        self.out = bytearray()
        self.acc = 0
        self.n = 0
        self.count = 0

    def put(self, v, width):
        for i in range(width - 1, -1, -1):
            self.acc = (self.acc << 1) | ((v >> i) & 1)
            self.n += 1
            self.count += 1
            if self.n == 8:
                self.out.append(self.acc)
                self.acc = 0
                self.n = 0

    def done(self):
        while self.n:
            self.put(0, 1)
        return bytes(self.out)


def count1_bits(values):
    """A granule's 576 values (each -1, 0 or +1) as count1 quads coded
    with table B: four bits, the quad (v, w, x, y) as 15 minus its value
    (assumed; the `where` step checks it), then a sign bit for each
    non-zero (1 = negative). Trailing zero quads are left out (the region
    ends where the granule's bits do)."""
    last = max((i for i, v in enumerate(values) if v), default=-1)
    b = Bits()
    for q in range(0, (last // 4 + 1) * 4, 4):
        quad = values[q:q + 4]
        code = (quad[0] != 0) << 3 | (quad[1] != 0) << 2 | (quad[2] != 0) << 1 | (quad[3] != 0)
        b.put(15 - code, 4)
        for v in quad:
            if v:
                b.put(1 if v < 0 else 0, 1)
    return b


def frame(granules, gain):
    """One frame: two granules of values (or None for silence)."""
    mains = [count1_bits(g) if g is not None else Bits() for g in granules]
    h = Bits()
    # Header: sync, MPEG-1, Layer III, no CRC, 320 kbit/s (14), 44.1 kHz
    # (0), no padding, private 0, mono (3), mode extension 0, copyright 0,
    # original 0, emphasis 0.
    h.put(0xFFF, 12)
    h.put(1, 1)
    h.put(1, 2)
    h.put(1, 1)
    h.put(14, 4)
    h.put(0, 2)
    h.put(0, 1)
    h.put(0, 1)
    h.put(3, 2)
    h.put(0, 2)
    h.put(0, 1)
    h.put(0, 1)
    h.put(0, 2)
    # Side information (mono, 17 bytes).
    h.put(0, 9)        # main_data_begin: no reservoir
    h.put(0, 5)        # private bits
    h.put(0, 4)        # scfsi
    for m in mains:
        h.put(m.count, 12)  # part2_3_length (no scale factor bits)
        h.put(0, 9)         # big_values
        h.put(gain, 8)      # global_gain
        h.put(0, 4)         # scalefac_compress: slen 0 and 0
        h.put(0, 1)         # window_switching_flag: long blocks
        for _ in range(3):
            h.put(0, 5)     # table_select
        h.put(0, 4)         # region0_count
        h.put(0, 3)         # region1_count
        h.put(0, 1)         # preflag
        h.put(0, 1)         # scalefac_scale
        h.put(1, 1)         # count1table_select: table B
    out = bytearray(h.done())
    body = Bits()
    for m in mains:
        data = m.done()
        for i in range(m.count):
            body.put(data[i // 8] >> (7 - i % 8) & 1, 1)
    out += body.done()
    assert len(out) <= FRAME_BYTES, len(out)
    out += bytes(FRAME_BYTES - len(out))
    return bytes(out)


def decode(mp3, out_dir, name):
    """Media Foundation's float PCM for `mp3` (bytes)."""
    src = out_dir / f"{name}.mp3"
    dst = out_dir / f"{name}.f32"
    src.write_bytes(mp3)
    r = subprocess.run(
        [
            "powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
            "-File", str(ROOT / "tools/music/mfdecode.ps1"), str(src), str(dst),
        ],
        capture_output=True, text=True, check=True,
    )
    pcm = np.fromfile(dst, dtype="<f4")
    return pcm, r.stdout.strip()


def where(out_dir):
    silent = [None, None]
    lines = [8, 9, 100, 300]
    frames = [frame(silent, 0)] * 4
    marks = []
    for k, line in enumerate(lines):
        g = [0] * GRANULE
        g[line] = 1
        marks.append(len(frames) * 2 * GRANULE)
        frames.append(frame([g, None], 180))
        frames += [frame(silent, 0)] * 3
    pcm, said = decode(b"".join(frames), out_dir, "where")
    print(said, "samples", len(pcm))
    for line, at in zip(lines, marks):
        # The output near where the granule was put.
        lo, hi = max(at - 2 * GRANULE, 0), at + 4 * GRANULE
        seg = pcm[lo:hi]
        nz = np.nonzero(np.abs(seg) > 1e-7)[0]
        if len(nz) == 0:
            print(f"line {line}: nothing near sample {at}")
            continue
        peak = int(np.argmax(np.abs(seg)))
        spec = np.abs(np.fft.rfft(seg))
        f = int(np.argmax(spec)) * RATE / len(seg)
        print(
            f"line {line}: output from {lo + nz[0]} to {lo + nz[-1]} (put at {at}), "
            f"peak {seg[peak]:+.6f} at {lo + peak}, its tone {f:.0f} Hz "
            f"(line {line}'s centre {(line + 0.5) * RATE / 2 / GRANULE:.0f} Hz)"
        )


def imdct_long(X):
    """The 36-point IMDCT and block type 0's sine window (11172-3,
    2.4.3.4.10.2, the closed forms)."""
    i = np.arange(36)[:, None]
    k = np.arange(18)[None, :]
    x = (np.cos(np.pi / 72 * (2 * i + 1 + 18) * (2 * k + 1)) * X[None, :]).sum(axis=1)
    return x * np.sin(np.pi / 36 * (np.arange(36) + 0.5))


def subbands(granules, gain):
    """Each granule's 576 values (no antialias: only lines the butterflies
    leave alone are used) through requantizing, the IMDCT, the overlap and
    the frequency inversion: 18 time slots of 32 subband samples each."""
    scale = 2.0 ** (0.25 * (gain - 210))
    prev = np.zeros((32, 18))
    slots = []
    for g in granules:
        xr = np.sign(g) * np.abs(g) ** (4 / 3) * scale
        out = np.zeros((32, 18))
        for sb in range(32):
            z = imdct_long(xr[sb * 18:(sb + 1) * 18])
            out[sb] = z[:18] + prev[sb]
            prev[sb] = z[18:]
        out[1::2, 1::2] *= -1
        slots += [out[:, t] for t in range(18)]
    return slots


def synthesis_rows(slots):
    """For each output sample, the 512 values D multiplies (11172-3's
    synthesis: V by the 64 x 32 matrix, U from V, 16 of U per sample)."""
    i = np.arange(64)[:, None]
    k = np.arange(32)[None, :]
    N = np.cos((16 + i) * (2 * k + 1) * np.pi / 64)
    V = np.zeros(1024)
    rows = []
    for S in slots:
        V = np.roll(V, 64)
        V[:64] = N @ S
        U = np.zeros(512)
        for a in range(8):
            U[a * 64:a * 64 + 32] = V[a * 128:a * 128 + 32]
            U[a * 64 + 32:a * 64 + 64] = V[a * 128 + 96:a * 128 + 128]
        for j in range(32):
            r = np.zeros(512)
            idx = j + 32 * np.arange(16)
            r[idx] = U[idx]
            rows.append(r)
    return np.array(rows)


def fit(out_dir):
    """The synthesis window D (512 taps) fitted by least squares from
    random +-1 values on the lines the antialias butterflies leave alone
    (8 and 9 of each subband), decoded by Media Foundation."""
    rng = np.random.default_rng(708)
    gain = 180
    granules = []
    for _ in range(2 * 60):
        g = np.zeros(GRANULE)
        for sb in range(32):
            for line in (8, 9):
                g[sb * 18 + line] = rng.choice([-1, 0, 1])
        granules.append(g)
    lead = [np.zeros(GRANULE)] * 4
    every = lead + granules + lead
    frames = [
        frame([[int(v) for v in every[k]], [int(v) for v in every[k + 1]]], gain)
        for k in range(0, len(every), 2)
    ]
    pcm, said = decode(b"".join(frames), out_dir, "fit")
    print(said)
    A = synthesis_rows(subbands(every, gain))
    best = None
    for delay in range(520, 540):
        n = min(len(A) - delay, len(pcm))
        rows, y = A[delay:delay + n], pcm[:n]
        D, *_ = np.linalg.lstsq(rows, y, rcond=None)
        res = np.sqrt(np.mean((rows @ D - y) ** 2))
        if best is None or res < best[0]:
            best = (res, delay, D, np.sqrt(np.mean(y ** 2)))
    res, delay, D, rms = best
    print(f"delay {delay} samples; residual {res:.3e} rms against the output's {rms:.3e}")
    print(f"the largest tap {D[np.argmax(np.abs(D))]:+.9f} at {np.argmax(np.abs(D))}")
    print("taps 0-15:", " ".join(f"{v:+.9f}" for v in D[:16]))
    np.save(out_dir / "D.npy", D)


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in ("where", "fit"):
        sys.exit(__doc__)
    out = Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    {"where": where, "fit": fit}[sys.argv[1]](out)


if __name__ == "__main__":
    main()
