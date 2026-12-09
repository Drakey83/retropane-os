"""rp-sbc's streams judged by an independent decoder (ffmpeg's).

`cargo test -p rp-sbc -- --ignored write_streams` writes the input and one
stream per setting into target/sbc-check; this decodes each, finds the
codec's delay, and prints per channel the gain (1.0: the subband scale is
the specification's) and the signal-to-noise ratio. ffmpeg's own SBC
encoder at the same bitrate is measured beside ours as a yardstick.

Usage: python -I tools/sbc/check.py <ffmpeg>
"""

import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

DIR = Path(__file__).resolve().parents[2] / "target" / "sbc-check"


def decode(ffmpeg, src, channels):
    with tempfile.TemporaryDirectory() as d:
        dst = Path(d) / "out.raw"
        subprocess.run(
            [ffmpeg, "-hide_banner", "-loglevel", "error", "-f", "sbc", "-i", str(src),
             "-f", "s16le", "-ac", str(channels), str(dst)],
            check=True,
        )
        return np.frombuffer(dst.read_bytes(), dtype="<i2").astype(float).reshape(-1, channels)


def judge(ref, got):
    """Delay, gain and SNR (dB) of `got` against `ref` (one channel)."""
    skip = 4410
    best = None
    for delay in range(0, 400):
        g = got[skip + delay: skip + delay + 44100]
        r = ref[skip: skip + len(g)]
        if len(g) < 44100:
            break
        gain = float(np.dot(r, g) / np.dot(g, g))
        noise = r - gain * g
        snr = 10 * np.log10(np.dot(r, r) / np.dot(noise, noise))
        if best is None or snr > best[2]:
            best = (delay, 1 / gain, snr)
    return best


def main():
    ffmpeg = sys.argv[1]
    ref = np.frombuffer((DIR / "input.raw").read_bytes(), dtype="<i2").astype(float).reshape(-1, 2)
    print(f"{'stream':14} {'ch':>2} {'delay':>5} {'gain':>7} {'SNR dB':>7}")
    for src in sorted(DIR.glob("*.sbc")):
        mono = src.stem.startswith("mono")
        out = decode(ffmpeg, src, 1 if mono else 2)
        for c in range(1 if mono else 2):
            d, g, snr = judge(ref[:, c], out[:, c])
            print(f"{src.stem:14} {c:>2} {d:>5} {g:>7.4f} {snr:>7.2f}")
        size = src.stat().st_size
        if not mono and "joint" in src.stem and "250" not in src.stem:
            # ffmpeg's encoder at the same bitrate, for comparison
            rate = int(size * 8 / 2.0)
            with tempfile.TemporaryDirectory() as tmp:
                theirs = Path(tmp) / "theirs.sbc"
                subprocess.run(
                    [ffmpeg, "-hide_banner", "-loglevel", "error", "-f", "s16le", "-ar", "44100",
                     "-ac", "2", "-i", str(DIR / "input.raw"), "-c:a", "sbc", "-b:a", str(rate),
                     "-f", "sbc", str(theirs)],
                    check=True,
                )
                out = decode(ffmpeg, theirs, 2)
                for c in range(2):
                    d, g, snr = judge(ref[:, c], out[:, c])
                    print(f"{'  ffmpeg ' + str(rate // 1000) + 'k':14} {c:>2} {d:>5} {g:>7.4f} {snr:>7.2f}")


if __name__ == "__main__":
    main()
