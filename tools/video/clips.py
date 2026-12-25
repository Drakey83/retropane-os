"""Makes the video tests' clips from generated patterns (no film of anyone's):

    python tools/video/clips.py [folder]        default target/clips

Each row is one thing the parser must read; `compare.py` then holds every
picture against FFmpeg's own decoder. Needs ffmpeg on the path.
"""

import subprocess
import sys
from pathlib import Path

# A moving test card, a zooming fractal, and a slow pan of both: edges,
# noise and vectors past the picture's border.
CARD = "testsrc2=size={s}:rate={r}"
FRACTAL = "mandelbrot=size={s}:rate={r}:end_pts=200"
LIFE = "life=size={s}:rate={r}:mold=10:ratio=0.1:death_color=#C83232:life_color=#00ff00"
SOUND = "sine=frequency=440:beep_factor=4:sample_rate=44100"

MPEG4 = ["-c:v", "mpeg4", "-bf", "0"]
# name, source, size, rate, frames, encoder
CLIPS = [
    ("i-h263.avi", CARD, "176x144", 25, 12, [*MPEG4, "-g", "1", "-q:v", "4"]),
    ("i-mpeg.avi", CARD, "176x144", 25, 12, [*MPEG4, "-g", "1", "-q:v", "5", "-mpeg_quant", "1"]),
    ("p-1mv.avi", CARD, "176x144", 25, 60, [*MPEG4, "-g", "60", "-q:v", "5"]),
    ("p-4mv.avi", FRACTAL, "176x144", 25, 60, [*MPEG4, "-g", "60", "-q:v", "4", "-flags", "+mv4"]),
    ("p-aic.avi", LIFE, "176x144", 25, 60, [*MPEG4, "-g", "20", "-q:v", "9", "-flags", "+mv4+aic"]),
    ("p-mpeg.avi", FRACTAL, "176x144", 25, 60, [*MPEG4, "-g", "60", "-q:v", "3", "-mpeg_quant", "1"]),
    ("p-low.avi", CARD, "320x240", 30, 90, [*MPEG4, "-g", "90", "-b:v", "150k", "-flags", "+mv4"]),
    ("b-2.avi", CARD, "320x240", 24, 72, ["-c:v", "mpeg4", "-bf", "2", "-g", "48", "-q:v", "4", "-flags", "+mv4"]),
    ("b-fractal.mp4", FRACTAL, "320x240", 24, 72, ["-c:v", "mpeg4", "-bf", "2", "-g", "48", "-q:v", "3", "-mpeg_quant", "1"]),
    ("packets.avi", CARD, "176x144", 25, 40, [*MPEG4, "-g", "20", "-q:v", "6", "-ps", "300"]),
    ("odd-size.avi", CARD, "200x120", 25, 30, [*MPEG4, "-g", "30", "-q:v", "5"]),
    ("vga.avi", FRACTAL, "640x480", 30, 60, ["-c:v", "mpeg4", "-bf", "2", "-g", "60", "-b:v", "1500k", "-flags", "+mv4"]),
    ("vga-card.mp4", CARD, "640x480", 24, 48, ["-c:v", "mpeg4", "-bf", "2", "-g", "48", "-b:v", "2500k"]),
]


def main():
    out = Path(sys.argv[1] if len(sys.argv) > 1 else "target/clips")
    out.mkdir(parents=True, exist_ok=True)
    jobs = []
    for name, source, size, rate, frames, encoder in CLIPS:
        sound = ["-c:a", "aac" if name.endswith("mp4") else "libmp3lame", "-b:a", "128k"]
        jobs.append(
            subprocess.Popen(
                ["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", source.format(s=size, r=rate),
                 "-f", "lavfi", "-i", SOUND, "-t", str(frames / rate),
                 "-pix_fmt", "yuv420p", "-threads", "1", "-bitexact", *encoder, *sound,
                 str(out / name)]
            )
        )
    bad = sum(j.wait() != 0 for j in jobs)
    print(f"{len(jobs) - bad} clips in {out}" + (f", {bad} FAILED" if bad else ""))
    return bad


if __name__ == "__main__":
    sys.exit(main())
