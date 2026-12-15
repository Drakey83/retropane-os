"""rp-sbc's decoder against ffmpeg's, on streams ffmpeg's own encoder wrote
(an independent encoder, as a phone's is): each sample of ours against
ffmpeg's decode of the same stream.

Usage: python -I tools/sbc/decode_check.py <ffmpeg>
"""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]


def run(*a, env=None):
    subprocess.run(a, check=True, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def main(ffmpeg):
    worst = 0
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        for rate in (44100, 48000):
            for kbps in (328, 229, 128):
                src, sbc, ref, ours = (d / f"{n}.{e}" for n, e in
                                       (("in", "wav"), ("s", "sbc"), ("ref", "raw"), ("ours", "raw")))
                run(ffmpeg, "-y", "-f", "lavfi", "-i",
                    f"aevalsrc=0.3*sin(2*PI*440*t)+0.05*random(1)|0.3*sin(2*PI*(200+2000*t)*t):s={rate}:d=3",
                    str(src))
                run(ffmpeg, "-y", "-i", str(src), "-c:a", "sbc", "-b:a", f"{kbps}k", "-f", "sbc", str(sbc))
                run(ffmpeg, "-y", "-f", "sbc", "-i", str(sbc), "-f", "s16le", "-ac", "2", str(ref))
                env = dict(os.environ, RP_SBC_IN=str(sbc), RP_SBC_PCM=str(ours))
                run("cargo", "test", "-q", "-p", "rp-sbc", "--lib", "decode_for_an_outside_check",
                    "--target-dir", str(ROOT / "target" / "xtt-player"), env=env)
                a = np.frombuffer(ref.read_bytes(), dtype="<i2").astype(int)
                b = np.frombuffer(ours.read_bytes(), dtype="<i2").astype(int)
                n = min(len(a), len(b))
                diff = np.abs(a[:n] - b[:n])
                worst = max(worst, int(diff.max()))
                print(f"{rate} Hz, {kbps} kbit/s: {n // 2} samples, ffmpeg {len(a) // 2}; "
                      f"largest difference {diff.max()}, mean {diff.mean():.3f}, "
                      f"exact {100 * (diff == 0).mean():.1f}%")
    print(f"worst {worst}")


if __name__ == "__main__":
    main(sys.argv[1])
