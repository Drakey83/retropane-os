"""Holds our films' sound decoders against FFmpeg's, sample by sample:

    cargo build --release -p rp-mp3 -p rp-ac3 --examples --features rp-ac3/flags
    python tools/video/compare_sound.py [ac3] [folder]     default target/sound

Layer II's, or with `ac3` AC-3's.

Makes its own sounds there (a sweep and noise, nobody's music): each table
of the standard, joint stereo, one channel, MPEG-2's low rates.
"""

import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

TOOL = Path("target/release/examples/layer2.exe")
SWEEP = ("aevalsrc='0.6*sin(2*PI*(60*t+1400*t*t))+0.1*random(0)-0.05|"
         "0.5*sin(2*PI*(9000*t-1000*t*t))+0.1*random(1)-0.05':s={r}:d=4")
# name, encoder, rate, channels, kbit/s
SOUNDS = [
    ("disc", "mp2", 48000, 2, 192), ("disc-most", "mp2", 48000, 2, 384), ("cd", "mp2", 44100, 2, 224),
    ("cd-80", "mp2", 44100, 2, 128), ("few", "mp2", 44100, 1, 48), ("few-32k", "mp2", 32000, 1, 32),
    ("one", "mp2", 48000, 1, 96), ("half", "mp2", 24000, 2, 96), ("half-one", "mp2", 16000, 1, 32),
    ("joint", "libtwolame", 48000, 2, 128), ("joint-cd", "libtwolame", 44100, 2, 192),
]


# AC-3. FFmpeg's own encoder never writes short blocks: Windows' does
# (`ac3_mf`), for clicks. Nobody here writes changes to the mask, phases
# turned over, old half rates or two channels apart: not held to anything.
SIX = ["0.35*sin(2*PI*(60*t+1400*t*t))+0.05*random(0)", "0.3*sin(2*PI*(9000*t-1000*t*t))+0.05*random(1)",
       "0.3*sin(2*PI*440*t)*(0.5+0.5*sin(5*t))+0.03*random(2)", "0.2*sin(2*PI*60*t)",
       "0.25*sin(2*PI*(300*t+900*t*t))+0.04*random(3)", "0.25*sin(2*PI*3000*t)+0.04*random(4)"]
CLICKS = [f"0.7*random({k})*lt(mod(t+{k * 0.03},0.25),0.004)+0.02*sin(2*PI*700*t)" for k in range(6)]
# name, encoder, rate, layout, channels, kbit/s, more
AC3 = [
    ("two", "ac3", 48000, "stereo", 2, 192, []), ("two-96", "ac3", 44100, "stereo", 2, 96, []),
    ("two-448", "ac3", 48000, "stereo", 2, 448, []), ("one", "ac3", 32000, "mono", 1, 64, []),
    ("disc", "ac3", 48000, "5.1(side)", 6, 448, []), ("disc-224", "ac3", 48000, "5.1(side)", 6, 224, []),
    ("disc-640", "ac3", 44100, "5.1(side)", 6, 640, []), ("five", "ac3", 48000, "5.0(side)", 5, 384, []),
    ("four", "ac3", 48000, "quad(side)", 4, 320, []), ("three", "ac3", 48000, "3.0", 3, 256, []),
    ("two-bass", "ac3", 48000, "2.1", 3, 192, []), ("three-bass", "ac3", 48000, "3.1", 4, 256, []),
    ("back", "ac3", 48000, "3.0(back)", 3, 256, []), ("centre-back", "ac3", 48000, "4.0", 4, 256, []),
    ("centre-back-bass", "ac3", 48000, "4.1", 5, 320, []),
    ("levels", "ac3", 48000, "5.1(side)", 6, 448, ["-center_mixlev", "0.5", "-surround_mixlev", "0.5"]),
    ("apart", "ac3", 48000, "stereo", 2, 128, ["-channel_coupling", "0"]),
    ("shared", "ac3", 48000, "stereo", 2, 128, ["-channel_coupling", "1", "-cpl_start_band", "4"]),
    ("quiet", "ac3", 48000, "stereo", 2, 192, ["-af", "volume=0.0008"]),
    ("windows", "ac3_mf", 48000, "stereo", 2, 192, []), ("clicks", "ac3_mf", 48000, "stereo", 2, 192, []),
]


def one_ac3(folder, name, encoder, rate, layout, channels, kbps, more):
    file, raw = folder / f"{name}.ac3", folder / f"{name}.raw"
    source = "|".join((CLICKS if name == "clicks" else SIX)[:channels])
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", f"aevalsrc='{source}':s={rate}:d=4:c={layout}",
                    *more, "-c:a", encoder, "-b:a", f"{kbps}k", file], check=True)
    tool = TOOL.with_name("ac3.exe")
    # Its noise off first (it is each decoder's own), then heard by both.
    subprocess.run([tool, file, raw, "still"], capture_output=True, check=True)
    said = subprocess.run([tool, file, raw], capture_output=True, text=True, check=True).stderr.strip()
    return held(name, file, raw, said, ["-c:a", "ac3", "-downmix", "mono" if channels == 1 else "stereo"])


def one(folder, name, encoder, rate, channels, kbps):
    file, raw = folder / f"{name}.mp2", folder / f"{name}.raw"
    joint = ["-mode", "joint_stereo"] if encoder == "libtwolame" else []
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", SWEEP.format(r=rate), "-c:a", encoder, *joint,
                    "-ac", str(channels), "-b:a", f"{kbps}k", file], check=True)
    said = subprocess.run([TOOL, file, raw], capture_output=True, text=True, check=True).stderr.strip()
    return held(name, file, raw, said, ["-c:a", "mp2float"])


def held(name, file, raw, said, decoder):
    theirs = subprocess.run(["ffmpeg", "-v", "error", "-flags2", "+skip_manual", *decoder, "-i", file, "-f", "f32le", "-"],
                            capture_output=True, check=True).stdout
    a = np.fromfile(raw, np.int16).astype(np.float64)
    b = np.clip(np.frombuffer(theirs, np.float32).astype(np.float64) * 32768, -32768, 32767)
    if len(a) != len(b):
        print(f"{name}: WRONG: {len(a)} samples, FFmpeg {len(b)}; {said}")
        return False
    d = a - b
    rms, most = np.sqrt((d * d).mean()), np.abs(d).max()
    # Rounding to 16 bits alone is 0.289.
    ok = rms < 0.32 and most < 1.6
    print(f"{name}: {'ok' if ok else 'WRONG'}: {said}, off by {rms:.3f} of a step RMS and {most:.2f} at most")
    return ok


def main():
    args = sys.argv[1:]
    ac3 = args[:1] == ["ac3"]
    folder = Path(args[ac3] if len(args) > ac3 else "target/sound")
    folder.mkdir(parents=True, exist_ok=True)
    with ThreadPoolExecutor(6) as pool:
        did = pool.map(lambda s: (one_ac3 if ac3 else one)(folder, *s), AC3 if ac3 else SOUNDS)
        return sum(not ok for ok in did)


if __name__ == "__main__":
    sys.exit(main())
