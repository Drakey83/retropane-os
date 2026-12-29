"""R860: RetroPane's startup and shutdown sounds, composed and rendered here.

The goal is an homage to Windows XP's or Vista's that anyone hears and gets (2026-12-25); of the ones made so
far the nod to Vista was the closest. The real ones were measured (figures in docs/design/start-stop.md; their
files are never kept here, nothing is sampled from them) and ours are built and balanced as they are, each tune
making the same gesture in notes of its own.

    python tools/shell-assets/start_sounds.py OUT_DIR [PAGE.html [REF_DIR]]

and `--keep Q` writes the picked pair to shell/player/data. The first writes
each sound as headphones get it and as the X51v's speaker is measured to play
it (docs/hw/audio.md, 2026-10-18), all at one loudness. With PAGE.html, a page
that plays them; with REF_DIR (xp-start.wav, xp-stop.wav, vista-start.wav,
vista-stop.wav) the real ones beside them, for the PC only, never committed.
"""
import subprocess
import sys
import wave
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np

RATE = 44_100
SPEAKER = [(100, -80), (220, -53.9), (262, -48.6), (330, -38.7), (440, -34.9),
           (523, -26.9), (660, -17.0), (800, -11.0), (1000, -5.8), (1500, -0.3),
           (2000, 0), (20_000, 0)]
RNG = np.random.default_rng(860)


def hz(name):
    k = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}[name[0]]
    return 440 * 2 ** ((k + name.count("#") + 12 * int(name[-1]) - 57) / 12)


def side(v, pan):
    a = (pan + 1) * np.pi / 4
    return np.stack([v * np.cos(a), v * np.sin(a)], 1) * 1.414


# What was measured of the real sounds: figures only, no sound of theirs.
# BALANCE: each band's share of the whole, dB. CURVE: loudness each 0.1 s, dB.
BANDS = [30, 60, 90, 125, 180, 250, 355, 500, 710, 1000, 1400, 2000, 2800, 4000, 5600, 8000, 11000]
BALANCE = {
    "xp-start": [-19.8, -9.9, -12.3, -13.2, -11.5, -8.5, -7.7, -7.5, -8.2, -13.3, -17.2, -26.6,
          -28.5, -36.5, -38.2, -46.9],
    "xp-stop": [-21.0, -10.4, -6.7, -15.3, -9.5, -6.7, -11.4, -12.2, -9.2, -15.4, -13.3,
          -28.3, -33.0, -39.7, -47.5, -54.5],
    "vista-start": [-48.7, -32.5, -31.5, -29.5, -16.7, -12.6, -10.1, -8.7, -5.5, -7.3, -6.6,
          -28.7, -31.6, -38.5, -40.0, -42.7],
    "vista-stop": [-46.5, -46.9, -46.9, -47.5, -46.3, -29.7, -34.5, -15.5, -9.5, -7.0, -31.8,
          -1.9, -34.2, -21.3, -31.1, -27.6],
}
CURVE = {
    "xp-start": [-13, -16, -14, -9, -7, -8, -6, -6, -3, -3, -2, -1, 0, -1, 0, -1, -1, -1, -2,
          -3, -2, -1, 0, 0, -1, -3, -5, -7, -7, -10, -13, -16, -19, -23, -27, -30, -32,
          -35, -37, -39, -41, -44, -43, -47, -51, -55, -56, -70],
    "xp-stop": [-6, -9, -7, -3, -2, 0, -2, -2, 0, -1, 0, 0, -3, -8, -11, -12, -12, -13, -15,
          -18, -19, -22, -26, -30, -31, -32, -33, -34, -37, -41, -43, -50],
    "vista-start": [-49, -7, -2, -5, -1, -3, -7, -10, -1, 0, -3, -3, -5, -9, -9, -10, -12, -12,
          -11, -13, -12, -12, -11, -11, -10, -11, -11, -11, -12, -11, -11, -11, -12,
          -14, -17, -18, -19, -22, -25, -27, -30, -35, -43, -60, -70, -70, -70, -70,
          -70, -70],
    "vista-stop": [-33, -14, -5, 0, -3, -11, -15, -22, -23, -28, -35, -43, -56, -70],
}


def strings(n, at, name, level, rise, hold, fall):
    """An ensemble holding a note: ten players, each a little off in pitch,
    slowly wavering, each in its own seat. Four overtones: a fifth and a
    seventh fall between the scale's notes and rub against the glass."""
    a, z = int(at * RATE), min(n, int((at + hold + 7 * fall) * RATE))
    t = np.arange(z - a) / RATE
    env = (1 - np.exp(-t / rise * 2.2)) * np.where(t < hold, 1, np.exp(-(t - hold) / fall))
    out, f = np.zeros((n, 2)), hz(name)
    for p in range(10):
        cents = RNG.normal(0, 3) + 2 * np.sin(2 * np.pi * (RNG.uniform(3.5, 5.5) * t + RNG.random()))
        turn = np.exp(1j * (2 * np.pi * np.cumsum(f * 2 ** (cents / 1200)) / RATE + RNG.uniform(0, 6.28)))
        h, now, v = 1, turn.copy(), 0
        while h <= 4:
            v = v + now.imag * h ** -1.1 / (1 + (h * f / 1500) ** 1.5)
            now, h = now * turn, h + 1
        out[a:z] += side(v * env, -.9 + 1.8 * p / 9)
    return out * level / 4


def bass(n, at, name, level, hold):
    """XP's bass: the note, one octave under it nearly as loud, and overtones
    enough that a small speaker still tells which note it is."""
    t = np.maximum(np.arange(n) / RATE - at, 0)
    f, v = hz(name), 0
    for h, a, d in [(.5, .62, 1.3), (1, 1, 1), (2, .5, .8), (3, .4, .7), (4, .3, .6),
                    (6, .22, .5), (8, .12, .4)]:
        for off in (.9985, 1.0015):
            v = v + a / 2 * np.exp(-t / (hold * d)) * np.sin(2 * np.pi * h * f * off * t)
    stop = np.where(t < hold, 1, np.exp(-(t - hold) / .18))
    return side(v * (1 - np.exp(-t / .035)) * stop * level, 0)


def glass(n, at, name, level, pan=0.0, ring=.7):
    """A soft glass tone, its overtones all in the note's own key (real glass's
    are not, and sound sour in a chord), each side a hair apart in pitch."""
    t = np.maximum(np.arange(n) / RATE - at, 0)
    f, out = hz(name), np.zeros((n, 2))
    for m, a, d in [(1, 1, 1), (2, .13, .6), (3, .03, .35), (4, .015, .25)]:
        for off, p in [(.9996, pan - .7), (1.0004, pan + .7)]:
            out += side(a * np.exp(-t / (ring * d)) * np.sin(2 * np.pi * m * f * off * t + p), np.clip(p, -1, 1))
    return out * (1 - np.exp(-t / .012))[:, None] * level * .6


def hall(x, t60, wet):
    """A computed hall: noise dying away, the highs and the deep sooner, its
    two sides unrelated."""
    n = int(RATE * 2.5)
    t, f = np.arange(n) / RATE, np.fft.rfftfreq(n, 1 / RATE)
    ir = np.zeros((n, 2))
    for lo, hi, k in [(30, 150, .8), (150, 400, .9), (400, 1500, 1), (1500, 4000, .8), (4000, 10000, .5)]:
        for c in (0, 1):
            b = np.fft.irfft(np.fft.rfft(RNG.standard_normal(n)) * ((f >= lo) & (f < hi)), n)
            ir[:, c] += b * 10 ** (-3 * t / (t60 * k))
    ir *= (1 - np.exp(-t / .03))[:, None]
    ir /= np.sqrt((ir ** 2).sum(0))
    size = 1 << int(np.ceil(np.log2(len(x) + n)))
    y = np.stack([np.fft.irfft(np.fft.rfft(x.mean(1) * .4 + x[:, c] * .6, size)
                               * np.fft.rfft(ir[:, c], size), size)[:len(x)] for c in (0, 1)], 1)
    return x + wet * y


def levels(x):
    k = RATE // 10
    return np.array([10 * np.log10((x[i:i + k] ** 2).mean() + 1e-12) for i in range(0, len(x) - k // 2, k)])


def shares(x):
    p = (np.abs(np.fft.rfft(x, axis=0)) ** 2).sum(1)
    f = np.fft.rfftfreq(len(x), 1 / RATE)
    return np.array([10 * np.log10(p[(f >= a) & (f < b)].sum() / p.sum() + 1e-9) for a, b in zip(BANDS, BANDS[1:])])


def fit(x, which, deeper):
    """Brought to the measured balance and loudness curve by smooth, slow
    changes; `deeper` dB more under 125 Hz."""
    want = np.array(BALANCE[which]) + np.array([deeper] * 3 + [deeper / 2] + [0] * (len(BANDS) - 5))
    mids = np.log(np.sqrt(np.array(BANDS[:-1]) * np.array(BANDS[1:])))
    curve = np.array(CURVE[which], float)
    n, pad = len(x), RATE // 2
    for turn in range(4):
        y = np.pad(x, ((pad, pad), (0, 0)))  # or its end wraps onto its start, a click
        f = np.fft.rfftfreq(len(y), 1 / RATE)
        g = np.interp(np.log(np.maximum(f, 20)), mids, np.clip(want - shares(x), -8, 8) * (turn == 0))
        g = np.where(f < 25, -60, g)
        x = np.fft.irfft(np.fft.rfft(y, axis=0) * 10 ** (g / 20)[:, None], len(y), axis=0)[pad:][:n]
        have = levels(x)
        k = min(len(have), len(curve))
        d = np.clip(curve[:k] - (have[:k] - have.max()), -15, 15) * .8
        d = np.convolve(np.pad(d, 1, "edge"), [.25, .5, .25], "valid")
        g = np.interp(np.arange(n) / RATE, np.arange(k) / 10 + .05, d)
        x = x * 10 ** (g / 20)[:, None]
    return x


# Vista's build, as measured: four pairs of glass notes climbing, at 0.1, 0.35,
# 0.72 and 1.0 s, then a held airy chord under their echo.
#
# Every note is one of E major's five (E F# G# B C#), so no two that ring
# together are ever a half step apart. M to O had G against G#, A against G#:
# testing by ear gave it at once; Vista's has none.
def wide(x, by):
    mid, sid = x.mean(1), (x[:, 0] - x[:, 1]) / 2 * by
    return np.stack([mid + sid, mid - sid], 1)


def climb(n, pairs, air, deep=(), ring=.8):
    x, y, z = np.zeros((n, 2)), np.zeros((n, 2)), np.zeros((n, 2))
    for i, (at, low, high) in enumerate(pairs):
        x += glass(n, at, low, .5, (-.4, .4)[i % 2], ring) + glass(n, at, high, .62, (.4, -.4)[i % 2], ring)
    for i, note in enumerate(air):
        y += strings(n, .8 + .1 * i, note, .30, .5, 2.3 - .1 * i, .3)
    for at, hold, low, chord in deep:
        z += bass(n, at, low, .8, hold)
        for note in chord:
            z += strings(n, at, note, .34, .3, hold, .3)
    return wide(hall(x, 1.9, .45) + y, 1.6) + hall(z, 1.6, .4)


def fall(n, pairs, deep=(), ring=.35):
    x, z = np.zeros((n, 2)), np.zeros((n, 2))
    for i, (at, *notes) in enumerate(pairs):
        for k, note in enumerate(notes):
            x += glass(n, at, note, .5, (-.6, .6, 0)[(i + k) % 3], ring)
    for at, hold, low, chord in deep:
        z += bass(n, at, low, .8, hold)
        for note in chord:
            z += strings(n, at, note, .34, .1, hold, .25)
    return hall(x, 1.2, .35) + hall(z, 1.4, .35)


VISTA = "vista-start"
SOUNDS = {
    "P": ((VISTA, 4.8, 0, climb,
           [(.10, "B4", "G#5"), (.35, "E5", "B5"), (.72, "G#5", "C#6"), (1.00, "B5", "E6")],
           ("E4", "B4", "F#4", "B3")),
          ("vista-stop", 1.4, None, fall, [(.10, "B5", "E6", "E7"), (.30, "G#5", "B5", "B6")])),
    "Q": ((VISTA, 4.8, None, climb,
           [(.10, "E5", "G#5"), (.35, "G#5", "C#6"), (.72, "E5", "B5"), (1.00, "B5", "E6")],
           ("E4", "B4", "G#4"),
           [(.10, .80, "C#2", ("G#2", "C#3", "G#3")), (1.00, 1.7, "E2", ("B2", "E3", "B3"))], 1.0),
          ("xp-stop", 2.4, None, fall, [(.10, "B5", "E6"), (.34, "G#5", "C#6"), (.62, "G#5", "B5")],
           [(.10, .45, "C#2", ("G#2", "G#3")), (.62, .6, "E2", ("B2", "E3", "B3"))], .5)),
    "R": ((VISTA, 4.8, 0, climb,
           [(.10, "E5", "B5"), (.35, "B5", "E6"), (.72, "G#5", "B5"), (1.00, "E6", "G#6")],
           ("E4", "B4", "E5", "B3"), (), 1.0),
          ("vista-stop", 1.4, None, fall, [(.10, "E5", "B5", "G#6", "B6", "E7")])),
}


def play(model, seconds, deeper, make, *score):
    global RNG
    RNG = np.random.default_rng(860)  # the same sound every time
    x = make(int(RATE * seconds), *score)
    if deeper is not None:  # None: a mix of its own, left as it was made
        x = fit(x, model, deeper)
    x[:200] *= np.linspace(0, 1, 200)[:, None]
    q = int(.35 * RATE)
    x[-q:] *= (np.cos(np.linspace(0, np.pi / 2, q)) ** 2)[:, None]
    return x


def speaker(x):
    n = len(x)
    m = np.pad(x.mean(1), (RATE, RATE))
    f = np.fft.rfftfreq(len(m), 1 / RATE)
    a, b = zip(*SPEAKER)
    gain = np.interp(np.log(np.maximum(f, 50)), np.log(a), b)
    m = np.fft.irfft(np.fft.rfft(m) * 10 ** (gain / 20), len(m))[RATE:][:n]
    m[:200] *= np.linspace(0, 1, 200)
    m[-RATE // 50:] *= np.linspace(1, 0, RATE // 50)
    return np.stack([m, m], 1)


def loud(x):
    """The loudest 400 ms, A-weighted, dB, both sides' power."""
    f = np.fft.rfftfreq(len(x) + RATE, 1 / RATE)
    f2 = np.maximum(f, 1) ** 2
    a = 12194**2 * f2**2 / ((f2 + 20.6**2) * (f2 + 12194**2)
                            * np.sqrt((f2 + 107.7**2) * (f2 + 737.9**2))) * 1.2589
    w = sum(np.fft.irfft(np.fft.rfft(np.pad(x[:, c], (0, RATE))) * a, len(x) + RATE) ** 2 for c in (0, 1)) / 2
    c, n = np.concatenate([[0], np.cumsum(w)]), int(.4 * RATE)
    return 10 * np.log10((c[n:] - c[:-n]).max() / n + 1e-20)


def save(path, x):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2), w.setsampwidth(2), w.setframerate(RATE)
        w.writeframes(np.round(np.clip(x, -1, 1) * 32767).astype("<i2").tobytes())


def read(path):
    with wave.open(str(path)) as w:
        x = np.frombuffer(w.readframes(w.getnframes()), "<i2").reshape(-1, w.getnchannels()) / 32768
        k = RATE // w.getframerate()
    if k > 1:  # brought to our rate exactly, by its spectrum
        n = len(x) * k
        x = np.stack([np.fft.irfft(np.fft.rfft(x[:, c]), n) * k for c in (0, 1)], 1)
    return x


def keep(name):
    """The picked pair as the OS keeps it: MP3, 22,050 Hz stereo, 64 kbit/s,
    no tag (why: docs/design/start-stop.md, "How the Axim plays it")."""
    for which, how in zip(("start", "stop"), SOUNDS[name]):
        x = play(*how)
        x = x * .9 / np.abs(x).max()
        raw = np.round(x * 32767).astype("<i2").tobytes()
        to = Path(__file__).resolve().parents[2] / "shell/player/data" / f"{which}.mp3"
        to.parent.mkdir(exist_ok=True)
        subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "s16le", "-ar", str(RATE), "-ac", "2", "-i", "-",
                        "-ar", "22050", "-c:a", "libmp3lame", "-b:a", "64k", "-write_xing", "0",
                        "-id3v2_version", "0", "-fflags", "+bitexact", str(to)], input=raw, check=True)
        print(to.name, to.stat().st_size, "bytes")


def main():
    if sys.argv[1] == "--keep":
        return keep(sys.argv[2])
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(6) as pool:
        todo = {}
        for name, (on, off) in SOUNDS.items():
            todo[name, "start"], todo[name, "stop"] = pool.submit(play, *on), pool.submit(play, *off)
        made = {k: v.result() for k, v in todo.items()}
    if len(sys.argv) > 3:
        for name in ("xp", "vista"):
            for which in ("start", "stop"):
                made[name, which] = read(Path(sys.argv[3]) / f"{name}-{which}.wav")
    for road, through in [("headphones", lambda x: x), ("speaker", speaker)]:
        got = {k: through(x) for k, x in made.items()}
        gains = {k: 10 ** (-loud(x) / 20) for k, x in got.items()}
        top = max(np.abs(got[k] * gains[k]).max() for k in got)
        for (name, which), x in got.items():
            save(out / f"{name}-{which}-{road}.wav", x * gains[name, which] * .9 / top)
    if len(sys.argv) > 2:
        from start_page import page
        page(out, sys.argv[2], [k for k in ("vista", *SOUNDS) if (k, "start") in made])


if __name__ == "__main__":
    main()
