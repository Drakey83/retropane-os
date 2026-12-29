"""Makes WMV3 films with Windows' own encoder that use the format's rarer
tools, from generated patterns, for `compare_wmv9.py`:

    python tools/video/wmv_films.py [folder]      default target/wmv/made

`wmv_encode.exe` must be in the folder. From Visual Studio's x64 prompt:

    cl /O2 /EHsc /std:c++17 tools\\video\\wmv_encode.cpp ole32.lib oleaut32.lib mfplat.lib mfuuid.lib
       wmcodecdspuuid.lib strmiids.lib propsys.lib dmoguids.lib
"""

import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

# Moving detail, then the same fading to black and back, then a fast turn.
SOURCES = {
    "small": (320, 240, "testsrc2=s=320x240:r=30:d=4,noise=alls=6:allf=t,fade=out:30:20:enable='lt(n,50)',fade=in:50:20:enable='gte(n,50)'"),
    "turn": (352, 288, "mandelbrot=s=352x288:r=30:start_scale=0.6:end_scale=0.05:end_pts=120,trim=duration=3,"
                       "rotate=0.4*sin(4*t):c=gray,fade=out:45:25:color=white"),
    "odd": (330, 250, "testsrc2=s=400x300:r=30:d=3,crop=330:250:x='35+34*sin(5*t)':y='25+24*cos(3*t)'"),
}
# The third of the description's four bytes: what the encoder won't say.
UNEVEN, OVERLAP, FAST = 0x10, 0x02, 0x80
# Source, kbit/s, the encoder's switches, bits put into the description.
# Uneven steps are used but not told by the encoder. It refuses overlap and
# fast color; they change no code, only the arithmetic, so a film told to
# have them is a fair test of two decoders against each other.
FILMS = {
    "plain": ("small", 300, [], 0),
    "between": ("small", 300, ["BFRAMES=1", "LOOKAHEAD=16"], 0),
    "between3": ("turn", 500, ["BFRAMES=3", "LOOKAHEAD=16"], 0),
    "poor": ("turn", 60, ["BFRAMES=1"], 0),
    "rich": ("turn", 4000, ["BFRAMES=1"], 0),
    "odd": ("odd", 500, ["BFRAMES=2", "LOOKAHEAD=16"], 0),
    "simple": ("small", 300, ["FILTER=0"], 0),
    "uneven": ("turn", 400, ["PERCEPTUAL=1"], UNEVEN),
    "uneven-between": ("odd", 300, ["PERCEPTUAL=1", "BFRAMES=1"], UNEVEN),
    "overlap": ("small", 120, [], OVERLAP),
    "overlap-between": ("turn", 80, ["BFRAMES=2"], OVERLAP),
    "fast": ("small", 300, [], FAST),
    "fast-between": ("odd", 300, ["BFRAMES=2"], FAST),
}


def run(*args):
    return subprocess.run([str(a) for a in args], capture_output=True, text=True)


def main():
    folder = Path(sys.argv[1] if len(sys.argv) > 1 else "target/wmv/made")

    def source(name):
        _, _, graph = SOURCES[name]
        made = run("ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", graph, "-pix_fmt", "yuv420p", "-f", "rawvideo", folder / f"{name}.yuv")
        assert made.returncode == 0, made.stderr

    def film(name):
        source, rate, switches, told_too = FILMS[name]
        w, h, _ = SOURCES[source]
        rcv = folder / f"{name}.rcv"
        made = run(folder / "wmv_encode.exe", folder / f"{source}.yuv", w, h, rate, rcv, *switches)
        told = "; ".join(made.stderr.strip().splitlines())
        if made.returncode:
            return f"{name}: FAILED {told}"
        film = bytearray(rcv.read_bytes())
        film[10] |= told_too
        rcv.write_bytes(film)
        # It ends the bitstream with an error that isn't one.
        run("ffmpeg", "-y", "-v", "quiet", "-i", rcv, "-c", "copy", folder / f"{name}.wmv")
        return f"{name}: {told}"

    with ThreadPoolExecutor(3) as pool:
        list(pool.map(source, SOURCES))
        print("\n".join(pool.map(film, FILMS)))


main()
