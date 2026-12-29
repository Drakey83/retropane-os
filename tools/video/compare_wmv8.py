"""Holds `rp-video`'s Windows Media 7 and 8 pictures against Windows' own
decoder's, film by film and picture by picture:

    python tools/video/compare_wmv8.py [folder]      default target/ms8

The films are .avi by `wmv_encode` (WMV_KIND=WMV2 or WMV1) and `rcv_avi.py`.
Pictures the CPU draws must be the same to the bit; the chip's (its software
twin's here) within a few steps, as `compare.py` says of the others.
"""

import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

TOOL = Path("target/release/examples/decode.exe").resolve()
WINDOWS = Path("target/wmv/made/wmv_decode.exe").resolve()


def one(film):
    wmv, theirs, ours = (film.with_suffix(s) for s in (".wmv", ".win", ".ours"))
    if not theirs.exists():
        subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", film, "-c", "copy", wmv], check=True)
        subprocess.run([WINDOWS, wmv, theirs], check=True, capture_output=True)
    run = subprocess.run([TOOL, film, ours, "even"], capture_output=True, text=True)
    if run.returncode:
        return f"{film.name}: FAILED {[l for l in run.stderr.splitlines() if 'BACKTRACE' not in l][-1:]}"
    w, h = map(int, re.search(r"\((\d+), (\d+)\)", run.stderr).groups())
    a, b = (np.fromfile(f, np.uint8) for f in (ours, theirs))
    size = w * h * 3 // 2
    k = min(len(a), len(b)) // size
    d = np.abs(a[:k * size].reshape(k, size).astype(np.int16) - b[:k * size].reshape(k, size))
    wrong = np.flatnonzero(d.any(axis=1))
    said = f"{len(a) // size} pictures, Windows {len(b) // size}; {run.stderr.strip().splitlines()[-1].split('; ')[2]}"
    if not len(wrong):
        return f"{film.name}: the same to the bit, {said}"
    mean = d.mean(axis=1)
    first = np.flatnonzero(d[wrong[0]])
    return (f"{film.name}: {len(wrong)} differ, first {wrong[0]} ({len(first)} bytes, from {first[0] % w},{first[0] // w}); "
            f"mean {d.mean():.4f}, worst picture {mean.max():.3f}, {d.max()} at most; {said}")


def main():
    folder = Path(sys.argv[1] if len(sys.argv) > 1 else "target/ms8")
    with ThreadPoolExecutor(3) as pool:
        print("\n".join(pool.map(one, sorted(f for f in folder.glob("*.avi") if "-nl" not in f.name))))


if __name__ == "__main__":
    main()
