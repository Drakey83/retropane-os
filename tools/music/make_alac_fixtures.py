"""rp-alac's test songs and FFmpeg's decode of each (R759).

Our own sounds encoded by the installed FFmpeg's ALAC encoder into M4A, and
decoded by FFmpeg's ALAC decoder (an independent implementation) into raw
PCM: 16-bit as s16le, 20 and 24-bit as s32le with the samples in the low
bits. Lossless, so ours must equal it sample for sample. Each calls on a
part of the codec: stereo that mixes (correlated channels), mono, silence
(the zero runs), 24-bit (its low bytes kept uncoded), loud white noise
(frames sent uncoded), long and short predictors, and an odd length (the
last frame partial).

Usage: python -I tools/music/make_alac_fixtures.py
"""

import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "kernel" / "alac" / "data"
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

MUSIC = (
    "aevalsrc=exprs='0.4*sin(2*PI*(200+300*t)*t)|0.35*sin(2*PI*(200+300*t)*t+0.3)':s=44100:d=0.7[c];"
    "anoisesrc=d=0.7:c=pink:seed=7:a=0.05:r=44100,aformat=channel_layouts=stereo[n];"
    "[c][n]amix=inputs=2:normalize=0"
)
GAPS = (
    "sine=f=330:d=0.25:r=44100,volume=0.5[a];anullsrc=r=44100:cl=mono:d=0.2[z];"
    "sine=f=550:d=0.25:r=44100,volume=0.3[b];[a][z][b]concat=n=3:v=0:a=1"
)
NOISE = "anoisesrc=d=0.4:c=white:seed=4:a=0.98:r=48000,aformat=channel_layouts=stereo"

# name, graph, channels, bits (16 or 24), prediction orders (min, max)
SONGS = [
    ("alac16-stereo", MUSIC, 2, 16, (4, 6)),
    ("alac16-mono-gaps", GAPS, 1, 16, (1, 2)),
    ("alac24-stereo", MUSIC, 2, 24, (4, 8)),
    ("alac24-noise", NOISE, 2, 24, (4, 6)),
    ("alac16-order30", MUSIC, 2, 16, (20, 30)),
]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, graph, ch, bits, (lo, hi) in SONGS:
        m4a = OUT / f"{name}.m4a"
        pcm = OUT / f"{name}.pcm"
        fmt = "s16p" if bits == 16 else "s32p"
        extra = ["-bits_per_raw_sample", "24"] if bits == 24 else []
        size = ["-min_prediction_order", str(lo), "-max_prediction_order", str(hi)]
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-filter_complex",
             f"{graph}[out]", "-map", "[out]", "-ac", str(ch), "-sample_fmt", fmt, *extra,
             "-c:a", "alac", *size, "-metadata", "title=Tone", "-metadata", "artist=RetroPane",
             str(m4a)],
            check=True,
        )
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-i", str(m4a),
             "-f", "s16le" if bits == 16 else "s32le", str(pcm)],
            check=True,
        )
        print(f"{name}: {m4a.stat().st_size} B song, {pcm.stat().st_size} B PCM")


if __name__ == "__main__":
    main()
