"""Holds `rp-wmv9`'s pictures against Windows' own decoder's, film by film:

    python tools/video/compare_wmv9.py [folder] [ffmpeg]    default target/wmv

Everything in the format is whole numbers, so the two must be the same to the
bit. `wmv_decode.cpp` must be built first (its head says how). A film that
isn't `WMV3` is passed over by name. What the films hold (B pictures, four
vectors, fades...) is printed with them: a tool no film uses is not proven by
this.

With `ffmpeg` it is FFmpeg's pictures instead. Those differ from Windows', and
so from ours, in P pictures with smoothing on and in B pictures near the
picture's border (`lib/wmv9/src/filter.rs`): use it to find which is which.
"""

import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

TOOL = Path("target/release/examples/wmv9.exe")
WINDOWS = Path("target/wmv/made/wmv_decode.exe")


def one(film, windows):
    who = "Windows" if windows else "FFmpeg"
    ours, theirs = film.with_suffix(".ours.yuv"), film.with_suffix(".theirs.yuv")
    probe = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name,width,height",
                            "-of", "csv=p=0", film], capture_output=True, text=True, check=True).stdout.strip().split(",")
    name, w, h = probe[0], int(probe[1]), int(probe[2])
    if name != "wmv3":
        return f"{film.name}: {name}, not this decoder's", None
    run = subprocess.run([TOOL, film, ours], capture_output=True, text=True)
    if "Refused(Size)" in run.stderr:
        return f"{film.name}: {w} x {h}, larger than is played", None
    if run.returncode:
        return f"{film.name}: FAILED {run.stderr.strip().splitlines()[-3:]}", False
    if windows:
        subprocess.run([WINDOWS, film, theirs], check=True)
    else:
        subprocess.run(["ffmpeg", "-y", "-v", "error", "-flags", "+bitexact", "-i", film, "-an", "-fps_mode", "passthrough",
                        "-pix_fmt", "yuv420p", "-f", "rawvideo", theirs], check=True)
    a, b = (np.fromfile(f, np.uint8) for f in (ours, theirs))
    ours.unlink()
    theirs.unlink()
    size = w * h + 2 * ((w + 1) // 2) * ((h + 1) // 2)
    told = "\n    ".join(run.stderr.strip().splitlines())
    if len(a) != len(b):
        return f"{film.name}: WRONG: {len(a) / size} pictures, {who} {len(b) / size}\n    {told}", False
    if np.array_equal(a, b):
        return f"{film.name}: the same to the bit, {len(a) // size} pictures\n    {told}", True
    a, b = a.reshape(-1, size), b.reshape(-1, size)
    wrong = np.flatnonzero((a != b).any(axis=1))
    first = np.flatnonzero(a[wrong[0]] != b[wrong[0]])
    where = f"pixel {first[0] % w}, {first[0] // w} of luma" if first[0] < w * h else f"byte {first[0] - w * h} of color"
    most = int(np.abs(a.astype(np.int16) - b).max())
    return (f"{film.name}: WRONG: {len(wrong)} of {len(a)} pictures, first picture {wrong[0]} at {where} "
            f"({len(first)} bytes of it), {most} at most\n    {told}"), False


def main():
    args = sys.argv[1:]
    windows = "ffmpeg" not in args
    folder = Path(next((a for a in args if a != "ffmpeg"), "target/wmv"))
    with ThreadPoolExecutor(4) as pool:
        results = list(pool.map(lambda f: one(f, windows), sorted(folder.glob("*.wmv"))))
    print("\n".join(r for r, _ in results))
    held = [ok for _, ok in results if ok is not None]
    if not held:
        print("no WMV3 film there: nothing was checked")
    return int(not held or not all(held))


if __name__ == "__main__":
    sys.exit(main())
