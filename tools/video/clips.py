"""Makes the video tests' clips from generated patterns (no film of anyone's):

    python tools/video/clips.py [folder]        default target/clips
    python tools/video/clips.py mpeg2 [folder]  MPEG-1 and MPEG-2 pictures in
                                                files of their own
    python tools/video/clips.py small [folder]  the engine's two test films,
                                                default services/video/testdata
    python tools/video/clips.py film [folder]   the films `rp-film` plays on
                                                the device, default target/clips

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

# The films inside the engine's tests and the emulator's bench image: as
# little as shows B pictures, four vectors and sound (`S10_SUM` in
# xtask/src/emu/gpu.rs is of small.avi: a new one has a new sum).
SMALL = ["-c:v", "mpeg4", "-bf", "2", "-g", "12", "-q:v", "12", "-flags", "+mv4"]
TINY = [
    ("small.avi", CARD, "96x80", 25, 50, SMALL),
    ("small.mp4", CARD, "96x80", 25, 50, SMALL),
    # A program stream as discs and capture cards write it, and MPEG-1's.
    ("small.mpg", CARD, "96x80", 25, 100, ["-c:v", "mpeg2video", "-bf", "2", "-g", "12", "-q:v", "12", "-f", "vob"]),
    ("tape.ts", CARD, "128x96", 25, 150, ["-c:v", "mpeg2video", "-bf", "2", "-g", "12", "-q:v", "20", "-f", "mpegts"]),
    ("disc.mpg", CARD, "96x80", 25, 50, ["-c:v", "mpeg2video", "-bf", "2", "-g", "12", "-q:v", "20", "-f", "vob"]),
    ("tv.ts", CARD, "96x80", 25, 60, ["-c:v", "mpeg2video", "-bf", "2", "-g", "12", "-q:v", "20", "-f", "mpegts"]),
    ("old.mpg", CARD, "96x80", 25, 50, ["-c:v", "mpeg1video", "-bf", "0", "-g", "12", "-q:v", "12", "-f", "mpeg"]),
]
# What the owner's own films are like: DivX and Xvid sizes and rates. A key
# picture every two seconds; all three fit one image (3.9 MB).
XVID = ["-c:v", "mpeg4", "-bf", "2", "-flags", "+mv4"]
FILM = [
    ("film-qvga.avi", CARD, "320x240", 24, 192, [*XVID, "-g", "48", "-b:v", "500k"]),
    ("film-vga.mp4", FRACTAL, "640x480", 24, 192, [*XVID, "-g", "48", "-b:v", "1200k"]),
    # (the film's size, 2026-12-25, and the next multiple of 16)
    ("film-wide.avi", CARD, "320x132", 24, 192, [*XVID, "-g", "48", "-b:v", "400k"]),
    ("film-wide144.avi", CARD, "320x144", 24, 192, [*XVID, "-g", "48", "-b:v", "400k"]),
    ("film-vga30.avi", CARD, "640x480", 30, 150, [*XVID, "-g", "60", "-b:v", "1500k"]),
]

# MPEG-1 and MPEG-2 (ADR-0042 amendment A): a row for each tool taken.
MPEG2 = ["-c:v", "mpeg2video", "-bf", "2", "-g", "12"]
FLAT = ",".join(["8", *["16"] * 31, *["40"] * 32])
STREAMS = [
    ("i.m2v", CARD, "176x144", 25, 12, [*MPEG2[:2], "-g", "1", "-q:v", "4"]),
    ("p.m2v", FRACTAL, "176x144", 25, 60, [*MPEG2[:2], "-g", "30", "-q:v", "3"]),
    ("b.m2v", CARD, "320x240", 24, 72, [*MPEG2, "-q:v", "4"]),
    ("table-one.m2v", LIFE, "176x144", 25, 40, [*MPEG2, "-q:v", "2", "-intra_vlc", "1"]),
    ("scan-two.m2v", FRACTAL, "176x144", 25, 40, [*MPEG2, "-q:v", "6"]),
    ("steps.m2v", FRACTAL, "320x240", 25, 40, [*MPEG2, "-b:v", "300k", "-non_linear_quant", "1", "-qmax", "28"]),
    ("dc-10.m2v", CARD, "176x144", 25, 40, [*MPEG2, "-q:v", "4", "-dc", "10"]),
    ("matrix.m2v", FRACTAL, "176x144", 25, 40, [*MPEG2, "-q:v", "4", "-intra_matrix", FLAT, "-inter_matrix", FLAT]),
    ("low.m2v", CARD, "352x288", 25, 60, [*MPEG2, "-b:v", "200k"]),
    ("best.m2v", LIFE, "176x144", 25, 24, [*MPEG2, "-q:v", "1", "-qmin", "1"]),
    ("odd-size.m2v", CARD, "200x120", 25, 30, [*MPEG2, "-q:v", "5"]),
    ("disc.m2v", FRACTAL, "720x480", 24, 48, [*MPEG2, "-b:v", "5000k"]),
    ("disc-pal.m2v", CARD, "720x576", 25, 36, [*MPEG2, "-b:v", "6000k"]),
    ("vcd.m1v", CARD, "352x240", 24, 60, ["-c:v", "mpeg1video", "-bf", "2", "-g", "12", "-b:v", "1150k"]),
    ("best.m1v", LIFE, "176x144", 25, 24, ["-c:v", "mpeg1video", "-bf", "2", "-g", "12", "-q:v", "1", "-qmin", "1"]),
]


def second_scan(film):
    """Says the pictures of `film` are in the second scan. FFmpeg writes that
    one only with pictures that may use fields, which we refuse; read this
    way it is another film, but the same one to every decoder."""
    data = bytearray(film.read_bytes())
    at = data.find(b"\0\0\1\xb5")
    while at >= 0:
        if data[at + 4] >> 4 == 8:
            data[at + 7] |= 4
        at = data.find(b"\0\0\1\xb5", at + 4)
    film.write_bytes(data)


def main():
    args = sys.argv[1:]
    small, film = args[:1] == ["small"], args[:1] == ["film"]
    streams = args[:1] == ["mpeg2"]
    args = args[small or film or streams:]
    out = Path(args[0] if args else "services/video/testdata" if small else "target/clips")
    out.mkdir(parents=True, exist_ok=True)
    jobs = []
    for name, source, size, rate, frames, encoder in (
            TINY if small else FILM if film else STREAMS if streams else CLIPS):
        sound = ["-c:a", "aac" if name.endswith("mp4") else "libmp3lame", "-b:a", "128k"]
        if small:
            sound = [*sound[:3], "32k", "-ac", "1"]
        if name.endswith(".mpg"):
            sound = ["-c:a", "mp2", "-b:a", "64k", "-ar", "48000", "-ac", "2"]
        # A disc's own sound.
        if name == "disc.mpg":
            sound = ["-c:a", "ac3", "-b:a", "224k", "-ar", "48000", "-ac", "6"]
        if name.endswith(".ts"):
            sound = ["-c:a", "ac3", "-b:a", "96k", "-ar", "48000", "-ac", "2"]
        if streams:
            sound = ["-an"]
        jobs.append(
            subprocess.Popen(
                ["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", source.format(s=size, r=rate),
                 "-f", "lavfi", "-i", SOUND, "-t", str(frames / rate),
                 "-pix_fmt", "yuv420p", "-threads", "1", "-bitexact", *encoder, *sound,
                 str(out / name)]
            )
        )
    bad = sum(j.wait() != 0 for j in jobs)
    if streams:
        second_scan(out / "scan-two.m2v")
    print(f"{len(jobs) - bad} clips in {out}" + (f", {bad} FAILED" if bad else ""))
    return bad


if __name__ == "__main__":
    sys.exit(main())
