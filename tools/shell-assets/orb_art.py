"""The carousel key's glass orb (spb-pages.md: "the dock's carousel key is a
Vista-style glass orb"; the owner, 2026-12-05: the carousel button in the
middle of the bottom bar, as SPB Mobile Shell's).

Vista's Start orb was a bitmap drawn by hand at each size. Ours is computed:
a sphere of near-black glass lit from above (a gloss cap over the top
half), our selection blue as a faint glow from its foot and round its rim
(ui.md's selection; colour only as an accent), and the carousel itself
inside it, a ring of cards seen from above with the front one lit. Every
pixel is the average of a 4 x 4 grid of samples, so the edges are smooth at
34 px, and the picture is made once here, not on the X51v.

Run: python -I tools/shell-assets/orb_art.py [--preview out.png]
Writes shell/core/src/orb_art.rs.
"""

import math
import os
import sys

OUT = os.path.join(os.path.dirname(__file__), "..", "..", "shell", "core", "src", "orb_art.rs")
SIZE = 34
C = SIZE / 2.0
R = 14.0  # the orb's radius; the glow reaches the picture's edge
BLUE = (0x7F, 0xD0, 0xFF)  # FOCUS, the selection blue


def over(dst, src):
    """`src` (r, g, b, a 0..1) over `dst`, premultiplied-free."""
    sr, sg, sb, sa = src
    dr, dg, db, da = dst
    a = sa + da * (1 - sa)
    if a <= 0:
        return (0.0, 0.0, 0.0, 0.0)
    f = lambda s, d: (s * sa + d * da * (1 - sa)) / a
    return (f(sr, dr), f(sg, dg), f(sb, db), a)


def in_card(px, py, cx, cy, w, h):
    return abs(px - cx) <= w / 2 and abs(py - cy) <= h / 2


def sample(x, y):
    dx, dy = x - C, y - C
    d = math.hypot(dx, dy)
    col = (0.0, 0.0, 0.0, 0.0)
    # The blue halo outside the rim.
    if d > R:
        t = max(0.0, 1 - (d - R) / (SIZE / 2 - R + 0.5))
        return (*BLUE, 0.35 * t * t)
    # The body: near-black glass, lighter toward the top.
    v = (dy / R + 1) / 2  # 0 top, 1 bottom
    top, bot = (52, 58, 70), (5, 7, 11)
    body = tuple(top[i] + (bot[i] - top[i]) * v for i in range(3))
    col = (*body, 0.96)
    # The foot's blue glow.
    foot = max(0.0, 1 - math.hypot(dx / (R * 0.9), (dy - R * 0.75) / (R * 0.55)))
    col = over(col, (*BLUE, 0.55 * foot))
    # The carousel inside: a floor ellipse and cards round it, from above.
    ex, ey, erx, ery = C, C + 3.0, 8.5, 3.2
    e = math.hypot((x - ex) / erx, (y - ey) / ery)
    if abs(e - 1) < 0.12:
        col = over(col, (*BLUE, 0.45))
    cards = []
    for k in range(7):
        a = math.pi / 2 + k * 2 * math.pi / 7  # k 0 at the front
        cx = ex + erx * math.cos(a)
        cy = ey + ery * math.sin(a) - 3.2
        depth = (math.sin(a) + 1) / 2  # 1 front, 0 back
        w = 2.4 + 2.6 * depth
        h = 3.6 + 4.0 * depth
        cards.append((depth, cx, cy, w, h, k == 0))
    for depth, cx, cy, w, h, front in sorted(cards):
        if in_card(x, y, cx, cy, w, h):
            if front:
                col = over(col, (235, 246, 255, 1.0))
            else:
                col = over(col, (200, 214, 230, 0.35 + 0.45 * depth))
    # The gloss cap: an ellipse over the top half, bright at its top.
    gy = (y - (C - R * 0.42)) / (R * 0.58)
    gx = dx / (R * 0.82)
    if gx * gx + gy * gy <= 1:
        t = (gy + 1) / 2  # 0 at the cap's top, 1 at its foot
        col = over(col, (255, 255, 255, 0.42 * (1 - t) ** 1.6 + 0.04))
    # The rim: a dark line and a faint light line inside it.
    if d > R - 1.0:
        col = over(col, (0, 0, 0, 0.75))
    elif d > R - 2.0:
        col = over(col, (*BLUE, 0.28 if dy > 0 else 0.0))
        col = over(col, (255, 255, 255, 0.18 if dy <= 0 else 0.06))
    return col


def pixel(px, py):
    acc = [0.0, 0.0, 0.0, 0.0]
    n = 4
    for j in range(n):
        for i in range(n):
            r, g, b, a = sample(px + (i + 0.5) / n, py + (j + 0.5) / n)
            acc[0] += r * a
            acc[1] += g * a
            acc[2] += b * a
            acc[3] += a
    a = acc[3] / (n * n)
    if a <= 0:
        return 0
    r, g, b = (acc[k] / acc[3] for k in range(3))
    q = lambda v: max(0, min(255, round(v)))
    return (q(a * 255) << 24) | (q(r) << 16) | (q(g) << 8) | q(b)


def main():
    px = [pixel(x, y) for y in range(SIZE) for x in range(SIZE)]
    lines = [
        "//! The carousel key's glass orb, made by `tools/shell-assets/orb_art.py`",
        "//! (spb-pages.md: a Vista-style glass orb; the owner, 2026-12-05: in the",
        "//! middle of the bottom bar). Do not edit.",
        "",
        "use rp_draw::{Argb, Image};",
        "",
        f"static ORB_PX: [Argb; {SIZE * SIZE}] = [",
    ]
    for k in range(0, len(px), 8):
        lines.append("    " + " ".join(f"0x{v:08X}," for v in px[k:k + 8]))
    lines += [
        "];",
        "",
        "/// The orb, its centre at the picture's centre.",
        "pub(crate) static ORB: Image = Image {",
        f"    w: {SIZE},",
        f"    h: {SIZE},",
        "    px: &ORB_PX,",
        "};",
        "",
    ]
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))
    if "--preview" in sys.argv:
        from PIL import Image

        out = sys.argv[sys.argv.index("--preview") + 1]
        img = Image.new("RGBA", (SIZE, SIZE))
        img.putdata([((v >> 16) & 255, (v >> 8) & 255, v & 255, v >> 24) for v in px])
        bg = Image.new("RGBA", (SIZE * 3, SIZE), (10, 11, 13, 255))
        bg.alpha_composite(img, (SIZE, 0))
        bg.resize((SIZE * 3 * 6, SIZE * 6), Image.NEAREST).save(out)


if __name__ == "__main__":
    main()
