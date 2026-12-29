"""The 2700G scaler's enlarging tables, computed (quality audit C73, R1151:
display.svctrl, display.svctrl-filter, display.vscoeff; CLAUDE.md rule 0).

Linux's one table is a windowed sinc: it puts back what a perfect sampler
kept. A film's pixels are averages of the scene over a pixel, and the panel's
smaller pixels are averages too, so the best weights are the ones with the
least expected error between those two, not a sinc's. For a scene whose
nearby points are alike as exp(-distance / L) (the usual model of natural
pictures) they come out of one small linear system a phase, exactly, for the
taps this chip has: 8 across and 4 down, eight phases, signed bytes summing
to 64.

    python tools/scaler-filter/enlarge.py [picture ...]

prints each scale's tables and, for each picture given, how close each comes
to the real one: the picture shrunk by area, then enlarged with Linux's table
and with ours, at the phases Linux's control words give and at the centred
ones (which of the two the chip can do is rp-blend's run to say: RP_BLEND_SIGS=C).
"""

import sys

import numpy as np

MBXFB_V = [0, 1, 0, -1, -2, -3, -4, -3, 0, 5, 13, 23, 34, 45, 55, 61, 64]
MBXFB_H = [0, 1, 1, -1, 0, 0, 0, 0, 0, 0, 1, 2, 2, 3, 2, 1, 0, -2, -5, -7, -9,
           -10, -9, -5, 0, 7, 17, 28, 39, 49, 57, 62, 64]
# The film sizes that enlarge by other than 2x (source / output).
SCALES = [(2, 3), (3, 4), (4, 5), (8, 9)]
ALIKE = 12.0  # L, in source pixels


def second(x, a):
    """The covariance of a point's average over width a with a unit pixel's,
    x apart, by integrating exp(-|d| / L) over both (numerically)."""
    u = (np.arange(40) + 0.5) / 40 - 0.5
    d = x + a * u[:, None] - u[None, :]
    return np.exp(-np.abs(d) / ALIKE).mean()


def weights(n_half, scale):
    """The half kernel (outer edge to centre) for output pixels `scale` of a
    source pixel wide."""
    half = np.zeros(n_half + 1, dtype=int)
    taps = n_half // 8
    for p in range(5):
        at = [i for i in range(-taps, taps + 1) if abs(8 * i - p) <= n_half]
        x = np.array([(8 * i - p) / 8 for i in at])
        r = np.array([[second(a - b, 1.0) for a in x] for b in x])
        c = np.array([second(a, scale) for a in x])
        n = len(x)
        kkt = np.block([[r, np.ones((n, 1))], [np.ones((1, n)), np.zeros((1, 1))]])
        w = np.linalg.solve(kkt, np.append(c, 1.0))[:n] * 64
        # Phases 0 and 4 mirror onto themselves: one byte for two taps.
        for k, i in enumerate(at):
            half[n_half - abs(8 * i - p)] = round(w[k])
        while True:
            s = sum(half[n_half - abs(8 * i - p)] for i in at)
            if s == 64:
                break
            # The byte whose rounding is furthest out, among those that count
            # what is missing.
            step = 1 if s < 64 else -1
            best = None
            for k, i in enumerate(at):
                twice = p == 4 or (p == 0 and i != 0)
                if twice and abs(64 - s) < 2:
                    continue
                e = step * (w[k] - half[n_half - abs(8 * i - p)])
                if best is None or e > best[0]:
                    best = (e, n_half - abs(8 * i - p))
            half[best[1]] += step
    return half


def enlarge(img, half, n_out, first):
    """`img`'s columns enlarged to n_out, the first output pixel at source
    place `first` (in pixels), each place taken to the nearest 1/8."""
    n_half = len(half) - 1
    n = img.shape[1]
    pitch = n / n_out
    out = np.zeros((img.shape[0], n_out))
    for k in range(n_out):
        d8 = round((first + k * pitch) * 8)
        for i in range((d8 - n_half) // 8, (d8 + n_half) // 8 + 1):
            d = abs(8 * i - d8)
            if d <= n_half:
                out[:, k] += half[n_half - d] / 64 * img[:, min(max(i, 0), n - 1)]
    return np.clip(np.round(out), 0, 255)


def area(img, n_out):
    """`img`'s columns averaged down to n_out."""
    n = img.shape[1]
    c = np.concatenate([np.zeros((img.shape[0], 1)), np.cumsum(img, axis=1)], axis=1)
    edge = np.arange(n_out + 1) * n / n_out
    lo = np.floor(edge).astype(int)
    v = c[:, lo] + (edge - lo) * (c[:, np.minimum(lo + 1, n)] - c[:, lo])
    return np.diff(v, axis=1) * n_out / n


def psnr(a, b, edge=16):
    d = a[:, edge:-edge] - b[:, edge:-edge]
    return 10 * np.log10(255 ** 2 / np.mean(d ** 2))


def main():
    pictures = []
    for path in sys.argv[1:]:
        from PIL import Image
        g = np.asarray(Image.open(path).convert('L'), dtype=float)
        pictures.append((path.replace('\\', '/').split('/')[-1], g))
    for num, den in SCALES:
        s = num / den
        h, v = weights(32, s), weights(16, s)
        print(f'{num}:{den} across {list(map(int, h))}\n     down   {list(map(int, v))}')
        for name, g in pictures:
            for way, img, linux, ours in (('across', g, MBXFB_H, h), ('down', g.T, MBXFB_V, v)):
                n = img.shape[1] // den * den
                real = img[:, :n]
                small = np.round(area(real, n // den * num))
                c = s / 2 - 0.5
                r = [psnr(enlarge(small, t, n, c), real) for t in (linux, ours)]
                print(f'  {name} {way}: centred, Linux {r[0]:.2f} dB, ours {r[1]:.2f} dB '
                      f'({r[1] - r[0]:+.2f})')


if __name__ == '__main__':
    main()
