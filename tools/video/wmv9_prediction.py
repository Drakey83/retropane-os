#!/usr/bin/env python3
"""What the 2700G's prediction makes of WMV9's (ADR-0042 amendment B4).

Chroma: WMV9 wants a bilinear sample at quarter pixels, rounded either way
picture by picture. The chip has MPEG's whole and half pixels (set-up bit 6
rounds a half down) and the mean of two samples, always rounded up. Every
position is tried with every pair the chip can average, over a picture's own
steps between neighbours.

Luma: WMV9's bicubic runs down first, then across, each rounded its own way.
A film drawn turned gets the two passes the other way round.
"""
import itertools
import numpy as np

rng = np.random.default_rng(1)
# A picture of soft shapes with some grain, as a film's is.
n = 256
f = np.fft.fftfreq(n)
r = np.hypot(*np.meshgrid(f, f)) + 1 / n
p = np.fft.ifft2(np.fft.fft2(rng.normal(size=(n, n))) / r ** 1.2).real
pic = np.clip(128 + 45 * p / p.std() + rng.normal(size=(n, n)) * 2, 0, 255).astype(int)


def at(dx, dy):
    return np.roll(pic, (-dy, -dx), (0, 1))


def wanted(x, y, rnd):
    a, b, c, d = at(0, 0), at(1, 0), at(0, 1), at(1, 1)
    x, y = 2 * x, 2 * y
    return ((8 - x) * (8 - y) * a + x * (8 - y) * b + (8 - x) * y * c
            + x * y * d + (28 if rnd else 32)) >> 6


def half(hx, hy, down):
    """The chip's sample hx, hy half pixels on."""
    x, y, fx, fy = hx >> 1, hy >> 1, hx & 1, hy & 1
    if fx and fy:
        s = at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)
        return (s + (1 if down else 2)) >> 2
    if fx or fy:
        return (at(x, y) + at(x + fx, y + fy) + (0 if down else 1)) >> 1
    return at(x, y)


print("chroma: quarters across, down | rounding | the best pair | wrong %, worst, mean error | "
      "one half-pixel vector alone: wrong %, worst, mean error")
spots = [(x, y) for y in range(3) for x in range(3)]
for rnd in (0, 1):
    for y in range(4):
        for x in range(4):
            if not (x & 1 or y & 1):
                want = wanted(x, y, rnd)
                assert (half(x >> 1, y >> 1, rnd) == want).all()
                continue
            want = wanted(x, y, rnd)
            best = None
            for (p1, p2), down in itertools.product(
                    itertools.combinations_with_replacement(spots, 2), (0, 1)):
                e = ((half(*p1, down) + half(*p2, down) + 1) >> 1) - want
                k = ((e ** 2).mean(), p1, p2, down, e)
                if best is None or k[0] < best[0]:
                    best = k
            e = best[4]
            one = min(((half(*q, d) - want) for q in spots for d in (0, 1)),
                      key=lambda e: (e ** 2).mean())
            say = lambda e: f"{100 * (e != 0).mean():5.1f} {abs(e).max():2d} {e.mean():+.3f}"
            print(f"  {x} {y} | {'down' if rnd else 'up  '} | {best[1]} {best[2]} "
                  f"{'down' if best[3] else 'up'} | {say(e)} | {say(one)}")

TAPS = {0: ((0, 1, 0, 0), 0), 1: ((-4, 53, 18, -3), 6), 2: ((-1, 9, 9, -1), 4), 3: ((-3, 18, 53, -4), 6)}
SHIFT = (0, 5, 1, 5)


def pass_(img, mode, axis):
    return sum(t * np.roll(img, 1 - k, axis) for k, t in enumerate(TAPS[mode][0]))


def bicubic(x, y, rnd, turned=False):
    """Down then across, as the standard; `turned`, across then down."""
    clip = lambda v: np.clip(v, 0, 255)
    first, second, m1, m2 = (0, 1, y, x) if not turned else (1, 0, x, y)
    if x and y:
        shift = (SHIFT[x] + SHIFT[y]) >> 1
        t = (pass_(pic, m1, first) + (1 << (shift - 1)) + rnd - 1) >> shift
        return clip((pass_(t, m2, second) + 64 - rnd) >> 7)
    mode, axis = (y, 0) if y else (x, 1)
    if not mode:
        return pic
    r = (1 - rnd) if (axis == 0) != turned else rnd
    s = TAPS[mode][1]
    return clip((pass_(pic, mode, axis) + (1 << (s - 1)) - r) >> s)


print("luma turned: quarters across, down | rounding | wrong %, worst, mean | with bit 6 the other way")
for rnd in (0, 1):
    for y in range(4):
        for x in range(4):
            if x or y:
                e = bicubic(x, y, rnd, True) - bicubic(x, y, rnd)
                o = bicubic(x, y, 1 - rnd, True) - bicubic(x, y, rnd)
                print(f"  {x} {y} | {'down' if rnd else 'up  '} | {say(e)} | {say(o)}")
