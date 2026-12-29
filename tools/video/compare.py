"""Holds `rp-video`'s pictures against FFmpeg's, clip by clip:

    python tools/video/compare.py [folder]      default target/clips

FFmpeg decodes with its floating-point transform (`-idct faani`), the
nearest it has to the ideal one the X51v's chip showed. The two may round
a sample apart, and a picture predicted from it carries that on, so what
must hold is: the same number of pictures, no macroblock concealed, and
every sample within a few steps.
"""

import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

TOOLS = Path("target/release/examples")
# Pictures in a file of their own: MPEG-1 and MPEG-2.
STREAMS = (".m1v", ".m2v")


def one(clip):
    ours, theirs = clip.with_suffix(clip.suffix + ".ours"), clip.with_suffix(clip.suffix + ".ffmpeg")
    tool = TOOLS / ("stream.exe" if clip.suffix in STREAMS else "decode.exe")
    run = subprocess.run([tool, clip, ours, "even"], capture_output=True, text=True)
    if run.returncode:
        return f"{clip.name}: FAILED {run.stderr.strip().splitlines()[-3:]}", False
    def ffmpeg(idct):
        subprocess.run(
            ["ffmpeg", "-y", "-v", "error", "-flags", "+bitexact", "-idct", idct, "-i", clip, "-an", "-fps_mode", "passthrough",
             "-pix_fmt", "yuv420p", "-f", "rawvideo", theirs], check=True)
        made = np.fromfile(theirs, np.uint8).astype(np.int16)
        theirs.unlink()
        return made

    w, h = map(int, re.search(r"\((\d+), (\d+)\)", run.stderr).groups())
    size = w * h * 3 // 2
    a, b, own = np.fromfile(ours, np.uint8).astype(np.int16), ffmpeg("faani"), ffmpeg("simple")
    ours.unlink()
    line = run.stderr.strip().splitlines()[-1]
    if len(a) != len(b):
        return f"{clip.name}: {len(a) / size} pictures, FFmpeg {len(b) / size}; {line}", False
    d, own = np.abs(a - b), np.abs(own - b)
    # FFmpeg has one transform for WMV2, so it has no spread of its own: the
    # most the rest of its family has.
    spread, most = (own.mean(), own.max()) if own.any() else (0.05, 2)
    ok = d.max() <= most + 1 and d.mean() <= spread * 1.5 + 0.001 and " 0 macroblocks" in line
    return (f"{clip.name}: {'ok' if ok else 'WRONG'}: {len(a) // size} pictures, off by {d.mean():.4f} on average and "
            f"{d.max()} at most (FFmpeg against itself {own.mean():.4f} and {own.max()}); {line}"), ok


def main():
    folder = Path(sys.argv[1] if len(sys.argv) > 1 else "target/clips")
    clips = sorted(p for p in folder.iterdir() if p.suffix in (".avi", ".mp4", ".mpg", ".ts", ".wmv", *STREAMS))
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(one, clips))
    print("\n".join(r for r, _ in results))
    return sum(not ok for _, ok in results)


if __name__ == "__main__":
    sys.exit(main())
