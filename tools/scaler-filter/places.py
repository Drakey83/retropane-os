"""Where the 2700G's scaler takes each output pixel from, held to rp-blend's
measured places and weights (RP_BLEND_SIGS=C), and what that costs a picture.

The rule, both directions, in 1/2048 of a source pixel (k the output pixel):
    place = k * step + first,   first across = SHCTRL's high half - 4.0,
                                first down   = SVCTRL's low half, whole pixels dropped,
then down to the 1/8 below; the weights are the table's at that 1/8.

    python tools/scaler-filter/places.py LOG [picture ...]

checks every line of the log (it fails on one that doesn't fit), then for each
picture gives the closeness to the real one: Linux's words and table, Linux's
table at the right place, and ours at the right place.
"""
import re
import sys

import numpy as np

from enlarge import MBXFB_H, MBXFB_V, area, weights

UP = {240: (2, 3), 320: (2, 3), 360: (3, 4), 480: (2, 3)}  # the run's table for each source width


def place8(k, step, first):
    """The place in 1/8 of a source pixel."""
    return (k * step + first) // 256


def weight(half, d8):
    n = len(half) - 1
    return half[n - abs(d8)] if abs(d8) <= n else 0


def shown(half, d8, luma):
    """The grey (0-255) the panel shows for the taps round place `d8`."""
    n = len(half) - 1
    y = sum(weight(half, 8 * i - d8) * luma(i) for i in range(-(-(d8 - n) // 8), (d8 + n) // 8 + 1)) / 64
    return min(max((y - 16) * 255 / 219, 0), 255)


def check(log, slip=0):
    """Every line's greys against the rule's (`slip`: the place moved by that
    many eighths, to show the check can tell)."""
    lines, bad, worst = 0, 0, 0.0
    for m in re.finditer(r'P10R (\d+)x(\d+) to (\d+)x(\d+) (across|down) (place|weights Linux|weights ours) (\w{8}): (.*)', log):
        sw, sh, ow, oh = map(int, m.group(1, 2, 3, 4))
        down, what, word = m.group(5) == 'down', m.group(6), int(m.group(7), 16)
        src, out, at = (sh, oh, 152) if down else (sw, ow, 24)
        step, base = src * 2048 // out, at * src // out - 2
        if down:
            first = word % 2048
        else:
            first = (word >> 16) - (4 << 11) if what == 'place' else 0
        half = MBXFB_V if down else MBXFB_H
        if what == 'weights ours':
            half = [int(x) for x in weights(len(half) - 1, np.divide(*UP[sw]))]
        if what == 'place':
            def luma(i):
                return 16 + min(max(i - base, 0) * 21, 219)
            # (the log's place back to the grey it was read from)
            got = [(float(v) - base) * 21 * 255 / 219 for v in m.group(8).split()]
        else:
            def luma(i):
                return 235 if i == base + 4 else 16
            got = [float(v) for v in m.group(8).split()]
        want = [shown(half, place8(k, step, first) + slip, luma) for k in range(at, at + 8)]
        off = max(abs(a - b) for a, b in zip(got, want))
        lines, worst = lines + 1, max(worst, off)
        if off > 5:  # of 255: about one step of a weight (4)
            bad += 1
            if not slip:
                print('DOES NOT FIT', m.group(0), '\n   greys', [round(g) for g in got], 'expected', [round(w) for w in want])
    if not slip:
        print(f'{lines} lines, {bad} do not fit; greys at most {worst:.1f} of 255 off')
    return lines, bad, worst


def scaled(img, half, n_out, first):
    n, nh = img.shape[1], len(half) - 1
    step = n * 2048 // n_out
    out = np.zeros((img.shape[0], n_out))
    for k in range(n_out):
        p = place8(k, step, first)
        for i in range(-(-(p - nh) // 8), (p + nh) // 8 + 1):
            out[:, k] += weight(half, 8 * i - p) / 64 * img[:, min(max(i, 0), n - 1)]
    return np.clip(np.round(out), 0, 255)


def best_first(num, den, n_out):
    """The start with the least mean square error of place over a row of
    `n_out`, the chip's rounding down and its cut-off step included; and that
    error's root, in pixels."""
    step = num * 2048 // den
    k = np.arange(n_out)
    right = (k + 0.5) * num / den - 0.5
    return min((float(np.sqrt(np.mean(((k * step + f) // 256 / 8 - right) ** 2))), f)
               for f in range(step // 2 - 1024 - 256, step // 2 - 1024 + 512))[::-1]


def psnr(a, b, e=16):
    return 10 * np.log10(255 ** 2 / np.mean((a[:, e:-e] - b[:, e:-e]) ** 2))


def main():
    log = open(sys.argv[1], encoding='utf-8', errors='replace').read()
    lines, bad, _ = check(log)
    ok = lines and not bad
    for slip in (-1, 1):
        n, b, w = check(log, slip)
        print(f'the rule moved {slip:+d} eighth: {b} of {n} lines do not fit, worst {w:.0f}')
    for num, den in ((1, 2), (2, 3), (3, 4), (4, 5), (8, 9)):
        for way, n in (('across', 480), ('down', 640)):
            f, e = best_first(num, den, n)
            word = f'SHCTRL first {f + (4 << 11):04X}' if way == 'across' else \
                f"SVCTRL low {f % 2048:04X}{', the source one line earlier' if f < 0 else ''}"
            print(f'{num}:{den} {way}: start {f / 2048:+.3f} pixel ({word}), {e:.3f} pixel off on average')
    for path in sys.argv[2:]:
        from PIL import Image
        g = np.asarray(Image.open(path).convert('L'), dtype=float)
        for num, den in ((1, 2), (2, 3), (3, 4), (4, 5), (8, 9)):
            for way, img, linux, linux_first in (('across', g, MBXFB_H, 0), ('down', g.T, MBXFB_V, 1024)):
                n = img.shape[1] // den * den
                real = img[:, :n]
                small = np.round(area(real, n // den * num))
                right, _ = best_first(num, den, n)
                ours = weights(len(linux) - 1, num / den)
                r = [psnr(scaled(small, t, n, f), real) for t, f in
                     ((linux, linux_first), (linux, right), (ours, right))]
                print(f"{path.replace(chr(92), '/').split('/')[-1]} {num}:{den} {way}: Linux's words {r[0]:.2f} dB, "
                      f'its table in the right place {r[1]:.2f}, ours there {r[2]:.2f}')
    sys.exit(not ok)


if __name__ == '__main__':
    main()
