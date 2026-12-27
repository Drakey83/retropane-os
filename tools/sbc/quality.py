"""rp-sbc's encoder settings compared on a real song by an independent decoder.

Encodes `<song.pcm>` (44.1 kHz 16-bit stereo, the X51v's 30% level applied
as the device does) through `cargo test -p rp-sbc song_for_an_outside_decoder`
once per variant, decodes each with ffmpeg, and prints per bitpool and
variant the signal-to-noise ratio over the whole song and the segmental SNR
(the mean over 20 ms segments, each clamped to -10..35 dB), and the
noise-to-mask ratio, a hearing-based measure (Brandenburg's NMR, one of
PEAQ's inputs): per 46 ms slice and critical band, the coding noise
against what the music masks there (Schroeder's spreading, Johnston's
tonality offset) or the threshold of hearing (Terhardt's, full scale at
92 dB SPL as PEAQ assumes). Lower is better; "audible" is the share of
band-slices whose noise is over its mask. Plain SNR counts treble left
out as damage even where nobody hears it; NMR doesn't.

Usage: python -I tools/sbc/quality.py <ffmpeg> <song.pcm> [bitpool ...]
"""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
VARIANTS = {
    "spec": {"RP_SBC_JOIN": "spec", "RP_SBC_BLOCKS": "15"},
    "error": {"RP_SBC_BLOCKS": "15"},
    "snr": {"RP_SBC_JOIN": "spec"},
    "error-snr": {},
}
FS = 44100
N, HOP = 2048, 1024


def bark(f):
    return 13 * np.arctan(0.00076 * f) + 3.5 * np.arctan((f / 7500) ** 2)


def ath_db(f):
    """Terhardt's threshold in quiet, dB SPL."""
    k = np.maximum(f, 20) / 1000
    return 3.64 * k ** -0.8 - 6.5 * np.exp(-0.6 * (k - 3.3) ** 2) + 1e-3 * k ** 4


FREQS = np.fft.rfftfreq(N, 1 / FS)
BANDS = np.minimum(bark(FREQS).astype(int), 24)
NB = 25
DZ = np.arange(NB)[:, None] - np.arange(NB)[None, :]  # maskee - masker
SPREAD = 10 ** ((15.81 + 7.5 * (DZ + 0.474) - 17.5 * np.sqrt(1 + (DZ + 0.474) ** 2)) / 10)
WIN = np.hanning(N)
# full scale (32767) sine = 92 dB SPL: a power at that level in the
# windowed spectrum, for placing the threshold of hearing
FULL = (32767 * WIN.sum() / 2) ** 2
ATH = np.array([
    np.min(10 ** ((ath_db(FREQS[BANDS == b]) - 92) / 10)) * FULL if np.any(BANDS == b) else 0
    for b in range(NB)
]) * np.array([max(1, np.sum(BANDS == b)) for b in range(NB)])


def nmr(ref, noise):
    """(mean NMR dB, % of band-slices audible) over both channels."""
    ratios = []
    for c in range(2):
        x, e = ref[:, c], noise[:, c]
        for i in range(0, len(x) - N, HOP):
            X = np.abs(np.fft.rfft(x[i:i + N] * WIN)) ** 2
            E = np.abs(np.fft.rfft(e[i:i + N] * WIN)) ** 2
            if X.sum() < FULL * 1e-7:  # silence: nothing to judge
                continue
            xs = np.bincount(BANDS, X, NB)
            es = np.bincount(BANDS, E, NB)
            # tonality from the spectral flatness (Johnston): 1 tone, 0 noise
            sfm = 10 * np.log10(np.exp(np.mean(np.log(X + 1e-9))) / (np.mean(X) + 1e-9))
            a = min(sfm / -60, 1.0)
            off = a * (14.5 + np.arange(NB)) + (1 - a) * 5.5
            mask = (SPREAD @ xs) * 10 ** (-off / 10)
            mask = np.maximum(mask, ATH)
            ratios.append(es / np.maximum(mask, 1e-9))
    r = np.concatenate(ratios)
    return 10 * np.log10(r.mean()), 100 * float((r > 1).mean())


def encode(song, bitpool, env_extra, dst):
    env = dict(os.environ, RP_SBC_SONG=str(song), RP_SBC_OUT=str(dst), RP_SBC_BITPOOL=str(bitpool))
    env.update(env_extra)
    subprocess.run(
        ["cargo", "test", "-q", "--release", "-p", "rp-sbc", "song_for_an_outside_decoder"],
        cwd=ROOT, env=env, check=True, capture_output=True,
    )


def decode(ffmpeg, src):
    with tempfile.TemporaryDirectory() as d:
        dst = Path(d) / "out.raw"
        subprocess.run(
            [ffmpeg, "-hide_banner", "-loglevel", "error", "-f", "sbc", "-i", str(src),
             "-f", "s16le", "-ac", "2", str(dst)],
            check=True,
        )
        return np.frombuffer(dst.read_bytes(), dtype="<i2").astype(float).reshape(-1, 2)


def measure(ref, got):
    """(whole-song SNR, segmental SNR) in dB, both channels, delay found."""
    skip, n = 44100, 44100
    best = None
    for delay in range(0, 400):
        g = got[skip + delay: skip + delay + n, 0]
        r = ref[skip: skip + n, 0]
        e = np.dot(r - g, r - g)
        if best is None or e < best[1]:
            best = (delay, e)
    d = best[0]
    m = min(len(ref), len(got) - d)
    r, g = ref[:m], got[d:d + m]
    noise = r - g
    snr = 10 * np.log10(np.sum(r * r) / max(np.sum(noise * noise), 1e-9))
    seg = 882
    k = m // seg
    rs = (r[:k * seg] ** 2).reshape(k, seg, 2).sum(axis=(1, 2))
    ns = (noise[:k * seg] ** 2).reshape(k, seg, 2).sum(axis=(1, 2))
    loud = rs > 1e3 * seg  # leave out silence
    segs = np.clip(10 * np.log10(rs[loud] / np.maximum(ns[loud], 1e-9)), -10, 35)
    return snr, float(segs.mean()), *nmr(r, noise)


def main():
    ffmpeg, song = sys.argv[1], Path(sys.argv[2]).resolve()
    pools = [int(b) for b in sys.argv[3:]] or [28, 33]
    raw = np.frombuffer(song.read_bytes(), dtype="<i2").astype(np.int64).reshape(-1, 2)
    ref = (raw * 9830 // 32767).astype(float)  # the X51v's 30%, as the test applies it
    print(f"{'bitpool':>7} {'variant':8} {'SNR dB':>7} {'segSNR dB':>9} {'NMR dB':>7} {'audible %':>9}")
    with tempfile.TemporaryDirectory() as tmp:
        for bp in pools:
            for name, env in VARIANTS.items():
                dst = Path(tmp) / f"{name}-{bp}.sbc"
                encode(song, bp, env, dst)
                snr, seg, n, aud = measure(ref, decode(ffmpeg, dst))
                print(f"{bp:>7} {name:8} {snr:>7.2f} {seg:>9.2f} {n:>7.2f} {aud:>9.2f}", flush=True)


if __name__ == "__main__":
    main()
