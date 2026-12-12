"""rp-mp3 against FFmpeg's decoder on LAME-made files (R708 step 4).

Makes test signals with FFmpeg (tones, a sweep, transients that force
short blocks, stereo that LAME codes middle/side; 44.1 and 22.05 kHz and
mono), encodes each with FFmpeg's LAME, decodes it with FFmpeg and with
rp-mp3's `decode` example, aligns the two (FFmpeg trims LAME's delay), and
prints each file's signal-to-difference ratio and largest difference.
Files live in local/music-test (made here, never committed).

Usage: python -I tools/music/compare_mp3.py
"""

import subprocess
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
DIR = ROOT / "local" / "music-test"
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"
CASES = [
    # name, aevalsrc expression (left|right), rate, channels, bitrate, extra
    ("tone-128", "0.5*sin(2*PI*440*t)|0.5*sin(2*PI*440*t)", 44100, 2, "128k", []),
    ("stereo-ms-192", "0.5*sin(2*PI*440*t)+0.2*sin(2*PI*3000*t)|0.45*sin(2*PI*440*t)+0.1*sin(2*PI*5000*t)", 44100, 2, "192k", []),
    ("sweep-320", "0.6*sin(2*PI*(100+4000*t)*t)|0.6*cos(2*PI*(100+4000*t)*t)", 44100, 2, "320k", []),
    ("transients-128", "0.8*sin(2*PI*1000*t)*lt(mod(t,0.37),0.02)+0.05*sin(2*PI*200*t)|0.7*random(0)*lt(mod(t,0.29),0.015)", 44100, 2, "128k", []),
    ("mono-64", "0.5*sin(2*PI*700*t)+0.3*sin(2*PI*2100*t)", 44100, 1, "64k", []),
    ("lsf-22k-64", "0.5*sin(2*PI*440*t)|0.4*sin(2*PI*880*t)", 22050, 2, "64k", []),
    ("lsf-22k-transients", "0.8*sin(2*PI*900*t)*lt(mod(t,0.31),0.02)|0.6*sin(2*PI*300*t)", 22050, 2, "48k", []),
]


def run(args):
    r = subprocess.run(args, capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(f"{args[0]} failed: {r.stderr[-800:]}")
    return r.stdout


def main():
    DIR.mkdir(parents=True, exist_ok=True)
    decode = ROOT / "target" / "debug" / "examples" / "decode.exe"
    run(["cargo", "build", "-q", "-p", "rp-mp3", "--example", "decode"])
    worst = None
    for name, expr, rate, ch, br, extra in CASES:
        mp3, ref, ours = DIR / f"{name}.mp3", DIR / f"{name}.ref.raw", DIR / f"{name}.ours.raw"
        run([str(FFMPEG), "-y", "-loglevel", "error", "-f", "lavfi", "-i", f"aevalsrc='{expr}':s={rate}:d=4",
             "-ac", str(ch), "-c:a", "libmp3lame", "-b:a", br, *extra, str(mp3)])
        run([str(FFMPEG), "-y", "-loglevel", "error", "-i", str(mp3), "-f", "s16le", "-acodec", "pcm_s16le", str(ref)])
        said = run([str(decode), str(mp3), str(ours)]).strip()
        # FFmpeg's at the file's own channels (its upmix would scale mono)
        a = np.fromfile(ref, dtype="<i2").astype(np.float64).reshape(-1, ch)
        b = np.fromfile(ours, dtype="<i2").astype(np.float64).reshape(-1, 2)[:, :ch]
        # FFmpeg trims LAME's delay: find our lead (0 to 3,000 samples)
        n = min(len(a), len(b) - 3000) - 10
        best = min(range(0, 3000), key=lambda k: np.abs(b[k : k + 4096, 0] - a[: 4096, 0]).sum())
        d = b[best : best + n] - a[:n]
        sig = np.sqrt((a[:n] ** 2).mean())
        err = np.sqrt((d**2).mean())
        snr = 20 * np.log10(sig / err) if err > 0 else float("inf")
        # in 16-bit steps: ISO 11172-4's full accuracy is under 1/sqrt(12)
        # (0.289) RMS against its exact reference; FFmpeg's is rounded too,
        # so two roundings meet here (two independent ones would give 0.41)
        print(f"{name:22} {said} | lead {best}, {n} samples: {snr:6.1f} dB, "
              f"error {err:.3f} of a step RMS, largest difference {np.abs(d).max():.0f}")
        worst = snr if worst is None else min(worst, snr)
    print(f"worst {worst:.1f} dB")


if __name__ == "__main__":
    sys.exit(main())
