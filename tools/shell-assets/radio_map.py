"""The small pictures of the Bluetooth and Wi-Fi map (R843, the pick F,
2026-12-25), for shell/core/src/radio_map.rs.

The picked picture was painted on the PC with distance shapes
(xtask/src/quick_mockups.rs, as of 648ec84b3): the same shapes here, each
layer of a well as one coverage mask, so a well is five words of a font in
any color and any share of its ring, and no picture a state. Beside them the
X51v small (docs/design/mockups/r940/x51v-140.png).

One file, four planes of bytes, each `w` wide (shell/core/src/radio_map.rs
`PLANES`; the image's build packs them, `rp_inflate::plane`):
  84 x 560  the X51v's red, green, blue and alpha, one under the other
  80 x 226  the disc (80 rows), the ring (80), the glow (66)
  48 x 268  the shine (28 rows), then the five marks (48 each)
   8 x 1780 the ring's hundred parts, clockwise from the top, 8 rows each,
            then its ten tenths, 28 x 28 each (a share is drawn as tenths and
            the parts over: at most 19 letters of a frame's 1,024)

    python -I tools/shell-assets/radio_map.py
"""
import pathlib

import numpy as np
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUT = ROOT / "shell/core/src"


def grid(w: int, h: int, cx: float, cy: float):
    """Each pixel's middle, from (`cx`, `cy`)."""
    x = np.arange(w) + 0.5 - cx
    y = np.arange(h) + 0.5 - cy
    return np.meshgrid(x, y)


def cover(d):
    """A distance (inside below 0) as coverage."""
    return np.clip(0.5 - d, 0, 1)


def seg(x, y, a, b):
    dx, dy = b[0] - a[0], b[1] - a[1]
    t = np.clip(((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy), 0, 1)
    return np.hypot(x - a[0] - dx * t, y - a[1] - dy * t)


def box(x, y, c, h, r):
    dx = np.maximum(np.abs(x - c[0]) - h[0] + r, 0)
    dy = np.maximum(np.abs(y - c[1]) - h[1] + r, 0)
    return np.hypot(dx, dy) - r


def wifi(x, y):
    dy = y - 12
    d = np.hypot(x, dy)
    best = d - 4.5
    for r in (13.0, 24.0):
        e = r * 0.707
        a = np.where(-dy >= np.abs(x), np.abs(d - r), np.hypot(np.abs(x) - e, dy + e))
        best = np.minimum(best, a - 3)
    return best


def rune(x, y):
    p = [(-9, -9), (9, 9), (0, 18), (0, -18), (9, -9), (-9, 9)]
    return np.min([seg(x, y, a, b) for a, b in zip(p, p[1:])], axis=0) - 2.6


def headset(x, y):
    arc = np.where(y <= 2, np.abs(np.hypot(x, y - 2) - 17) - 2.6, 1e9)
    return np.minimum(arc, box(np.abs(x), y, (16, 8), (5, 9), 3.5))


def pad(x, y):
    body = np.minimum(
        box(x, y, (0, 0), (17, 9), 8), np.hypot(np.abs(x) - 15, y - 6) - 8
    )
    holes = np.minimum(
        np.minimum(seg(x, y, (-13.5, 0), (-6.5, 0)), seg(x, y, (-10, -3.5), (-10, 3.5))),
        np.hypot(x - 10, y) - 1.5,
    ) - 1.4
    return np.maximum(body, -holes)


def pc(x, y):
    d = np.maximum(
        box(x, y, (0, -4), (20, 13), 3), -box(x, y, (0, -4), (16.5, 9.5), 1)
    )
    d = np.minimum(d, box(x, y, (0, 12), (3, 4), 0.5))
    return np.minimum(d, box(x, y, (0, 17), (11, 2), 1.5))


def main() -> None:
    byte = lambda a: np.round(np.clip(a, 0, 1) * 255).astype(np.uint8)
    pda = np.asarray(
        Image.open(ROOT / "docs/design/mockups/r940/x51v-140.png").convert("RGBA")
    )
    assert pda.shape == (140, 84, 4)
    # the screen's own depth, 5, 6 and 5 bits, rounded as it rounds
    rgb = pda.astype(np.uint16)
    planes = []
    for k, bits in enumerate((5, 6, 5, 6)):
        top = (1 << bits) - 1
        v = (rgb[:, :, k] * top + 127) // 255
        planes.append(((v << (8 - bits)) | (v >> (2 * bits - 8))).astype(np.uint8))
    planes[3][pda[:, :, 3] == 0] = 0
    for k in range(3):
        planes[k][planes[3] == 0] = 0
    picture = np.vstack(planes)

    x, y = grid(80, 80, 40, 40)
    r = np.hypot(x, y)
    disc, ring = cover(r - 39), cover(np.abs(r - 36.5) - 2.5)
    x2, y2 = grid(80, 66, 40, 33)
    r2 = np.hypot(x2, y2)
    # four discs of 9%, one over the other, as one: 1 at their middle
    left = np.ones_like(r2)
    for k in range(4):
        left *= 1 - 0.09 * cover(r2 - 14 - 6 * k)
    glow = (1 - left) / (1 - 0.91**4)
    wide = np.vstack([disc, ring, glow])

    x3, y3 = grid(48, 28, 24, 14)
    shine = cover(np.hypot(x3 / 1.7, y3) - 14)
    xm, ym = grid(48, 48, 24, 24)
    marks = [cover(m(xm, ym)) for m in (wifi, rune, headset, pad, pc)]
    mid = np.vstack([shine, *marks])

    t = np.mod(np.arctan2(x, -y) / (2 * np.pi), 1)
    part = np.minimum((t * 100).astype(int), 99)
    cells, at = [], []
    for k in range(100):
        m = np.where(part == k, byte(ring), 0)
        rows, cols = np.nonzero(m)
        px, py = min(cols.min(), 72), min(rows.min(), 72)
        assert np.ptp(cols) < 8 and np.ptp(rows) < 8, k
        cells.append(m[py : py + 8, px : px + 8])
        at.append((px, py))
    for k in range(10):
        m = np.where(part // 10 == k, byte(ring), 0)
        rows, cols = np.nonzero(m)
        px, py = min(cols.min(), 52), min(rows.min(), 52)
        assert np.ptp(cols) < 28 and np.ptp(rows) < 28, k
        cells.append(m[py : py + 28, px : px + 28].reshape(98, 8))
        at.append((px, py))
    parts = np.vstack(cells).astype(np.uint8)
    data = b"".join(
        a.tobytes() for a in (picture, byte(wide), byte(mid), parts)
    )
    (OUT / "radio-map.planes").write_bytes(data)
    # each part's corner in the well: a byte each way
    (OUT / "radio-map.at").write_bytes(bytes(v for p in at for v in p))
    print(len(data), "bytes")


if __name__ == "__main__":
    main()
