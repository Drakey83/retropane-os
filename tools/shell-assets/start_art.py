"""The Start button's mark (R127): D, horizon, the pick of 2026-12-25 for
now, until the OS has a logo designed with the user (R1218). The other
three candidates stay here for that talk.

Windows Mobile's Start wore Microsoft's flag; Vista's orb was that flag in a
bitmap drawn by hand at each size. Ours is never a flag nor four panes
(CLEANROOM.md): each candidate is computed as real black glass, lit from
above as the bar's own orb is (`orb_art.py`), every pixel the average of a
6 x 6 grid of samples, at the size it shows at.

  orb      the bar's black glass orb with a cut-glass R
  panes    two sheets of black glass, one behind the other, light caught on
           their edges: the "pane" in RetroPane
  handheld the X51v itself in black glass, its screen lit
  horizon  a black glass globe with first light along its rim

Run: python -I tools/shell-assets/start_art.py [folder]
Writes shell/core/src/start_art.rs (the picked mark); with a folder, also
every candidate as <name>-24.png (the bar's size) and <name>-96.png.
"""

import math
import os
import sys

from PIL import Image

BLUE = (0x7F, 0xD0, 0xFF)  # FOCUS, the selection blue
S = 24.0  # the design's own square


def over(dst, src):
    sr, sg, sb, sa = src
    dr, dg, db, da = dst
    a = sa + da * (1 - sa)
    if a <= 0:
        return (0.0, 0.0, 0.0, 0.0)
    f = lambda s, d: (s * sa + d * da * (1 - sa)) / a
    return (f(sr, dr), f(sg, dg), f(sb, db), a)


def lerp(a, b, t):
    t = max(0.0, min(1.0, t))
    return tuple(a[i] + (b[i] - a[i]) * t for i in range(3))


def globe(x, y, r=11.0):
    """A black glass sphere: body, foot glow, gloss cap, rim. None outside."""
    dx, dy = x - S / 2, y - S / 2
    d = math.hypot(dx, dy)
    if d > r:
        return None
    col = (*lerp((62, 70, 84), (4, 6, 10), (dy / r + 1) / 2), 0.98)
    foot = max(0.0, 1 - math.hypot(dx / (r * 0.95), (dy - r * 0.85) / (r * 0.6)))
    return over(col, (*BLUE, 0.6 * foot))


def gloss(col, x, y, r=11.0):
    dx, dy = x - S / 2, y - S / 2
    d = math.hypot(dx, dy)
    gy, gx = (dy + r * 0.44) / (r * 0.5), dx / (r * 0.78)
    if gx * gx + gy * gy <= 1:
        col = over(col, (255, 255, 255, 0.5 * (1 - (gy + 1) / 2) ** 1.5 + 0.03))
    if d > r - 0.8:
        col = over(col, (170, 200, 225, 0.55 if dy < 0 else 0.35))
    return col


def seg(x, y, x0, y0, x1, y1):
    """Distance from a point to a line piece."""
    vx, vy = x1 - x0, y1 - y0
    t = max(0.0, min(1.0, ((x - x0) * vx + (y - y0) * vy) / (vx * vx + vy * vy)))
    return math.hypot(x - x0 - t * vx, y - y0 - t * vy)


def orb(x, y):
    col = globe(x, y)
    if col is None:
        return (0.0, 0.0, 0.0, 0.0)
    # The R: a stem, a bowl and a leg, 2.2 wide.
    bowl = abs(math.hypot((x - 12.6), (y - 9.6)) - 2.9) if x > 12.6 else min(
        seg(x, y, 9.4, 6.7, 12.6, 6.7), seg(x, y, 9.4, 12.5, 12.6, 12.5))
    r = min(seg(x, y, 9.2, 6.7, 9.2, 17.6), bowl, seg(x, y, 12.2, 12.5, 15.4, 17.6))
    col = gloss(col, x, y)
    if r < 1.15:
        col = over(col, (*lerp((255, 255, 255), (176, 214, 240), (y - 6) / 12), 1.0))
    return col


def sheet(col, x, y, cx, cy, w, h, lean, near):
    """A sheet of glass leaning: its edge light, a sheen across it."""
    u = (x - cx) / w
    v = (y - cy - (x - cx) * lean) / h
    if abs(u) > 0.5 or abs(v) > 0.5:
        return col
    body = lerp((70, 80, 96), (8, 11, 17), v + 0.5)
    col = over(col, (*body, 0.94 if near else 0.8))
    if v + 0.5 < 0.52 - (u + 0.5) * 0.25:
        col = over(col, (255, 255, 255, 0.24 if near else 0.12))
    foot = max(0.0, v * 2) ** 2
    col = over(col, (*BLUE, 0.42 * foot))
    ex, ey = (0.5 - abs(u)) * w, (0.5 - abs(v)) * h
    if min(ex, ey) < 0.95:
        lit = 0.95 if (ey < 0.95 and v < 0) or (ex < 0.95 and u < 0) else 0.6
        col = over(col, (*lerp((255, 255, 255), BLUE, v + 0.5), lit if near else lit * 0.7))
    return col


def panes(x, y):
    col = (0.0, 0.0, 0.0, 0.0)
    col = sheet(col, x, y, 15.2, 9.6, 13.0, 13.6, -0.16, False)
    return sheet(col, x, y, 8.8, 14.0, 13.6, 14.2, -0.16, True)


def rrect(x, y, x0, y0, x1, y1, r):
    """Signed distance to a rounded rectangle (inside is negative)."""
    qx = abs(x - (x0 + x1) / 2) - (x1 - x0) / 2 + r
    qy = abs(y - (y0 + y1) / 2) - (y1 - y0) / 2 + r
    return math.hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - r


def handheld(x, y):
    d = rrect(x, y, 4.6, 0.8, 19.4, 23.2, 2.8)
    if d > 0:
        return (0.0, 0.0, 0.0, 0.0)
    col = (*lerp((84, 94, 110), (10, 13, 19), y / S), 0.98)
    if d > -0.95:
        col = over(col, (*lerp((235, 244, 252), (110, 150, 180), y / S), 0.85))
    s = rrect(x, y, 6.7, 3.2, 17.3, 16.6, 0.7)
    if s < 0:
        # The screen lit: first light over a dark land.
        t = (y - 3.2) / 13.4
        col = (*lerp((22, 60, 104), (150, 216, 255), t * 1.25), 1.0)
        if x + y * 0.8 < 15.4:
            col = over(col, (255, 255, 255, 0.26))
    # The D-pad and two keys.
    if math.hypot(x - 12, y - 19.9) < 1.75:
        col = over(col, (226, 238, 248, 0.95))
    if abs(y - 19.9) < 0.6 and 1.6 < abs(abs(x - 12) - 4.0) + 1.6 < 2.8:
        col = over(col, (190, 206, 222, 0.8))
    return col


def horizon(x, y):
    r = 11.0
    col = globe(x, y)
    if col is None:
        return (0.0, 0.0, 0.0, 0.0)
    # The world's limb: a larger dark circle rising across the lower half.
    limb = math.hypot(x - 12, y - 31.5) - 17.0
    col = (*lerp((14, 20, 32), (34, 78, 124), (y - 1) / 15), 0.98)
    if limb < 0:
        col = (*lerp((10, 15, 24), (2, 3, 6), -limb / 6), 1.0)
    side = max(0.0, 1 - abs(x - 12) / 12.5)
    air = math.exp(-max(limb, 0) / 2.4) if limb >= 0 else math.exp(limb / 0.7)
    col = over(col, (*BLUE, 0.9 * air * side))
    sun = math.exp(-((x - 12) ** 2 / 11 + limb ** 2 / 1.5))
    col = over(col, (255, 250, 238, min(1.0, 1.15 * sun)))
    return gloss(col, x, y, r)


PICK = "horizon"
OUT = os.path.join(os.path.dirname(__file__), "..", "..", "shell", "core", "src", "start_art.rs")
GLOBE = os.path.join(os.path.dirname(__file__), "..", "..", "shell", "today", "src", "start-globe.planes")
MARKS = {"orb": orb, "panes": panes, "handheld": handheld, "horizon": horizon}


def draw(fn, size, n=6):
    out = []
    k = S / size
    for py in range(size):
        for px in range(size):
            acc = [0.0] * 4
            for j in range(n):
                for i in range(n):
                    r, g, b, a = fn((px + (i + 0.5) / n) * k, (py + (j + 0.5) / n) * k)
                    acc[0] += r * a
                    acc[1] += g * a
                    acc[2] += b * a
                    acc[3] += a
            a = acc[3]
            out.append((0, 0, 0, 0) if a <= 0 else tuple(
                max(0, min(255, round(v))) for v in (acc[0] / a, acc[1] / a, acc[2] / a, a * 255 / (n * n))))
    img = Image.new("RGBA", (size, size))
    img.putdata(out)
    return img


def write_rs():
    img = draw(MARKS[PICK], 24)
    px = [(a << 24) | (r << 16) | (g << 8) | b for r, g, b, a in img.getdata()]
    lines = [
        "//! The Start button's mark, made by `tools/shell-assets/start_art.py`",
        "//! (R127: the owner's pick D, 2026-12-25). Do not edit.",
        "",
        "use rp_draw::{Argb, Image};",
        "",
        f"static MARK_PX: [Argb; {len(px)}] = [",
    ]
    for k in range(0, len(px), 8):
        lines.append("    " + " ".join(f"0x{v:08X}," for v in px[k : k + 8]))
    lines += [
        "];",
        "",
        "/// The mark, 24 px square.",
        "pub(crate) static MARK: Image = Image {",
        "    w: 24,",
        "    h: 24,",
        "    px: &MARK_PX,",
        "};",
        "",
    ]
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))


def write_globe():
    """The startup and shutdown screens' globe (R860), 160 px: its R, G, B and
    A planes, the left half alone when the right mirrors it. The image packs it
    (shell/today/build.rs) and unpacks it as it starts."""
    side = 160
    px = list(draw(MARKS[PICK], side, 3).getdata())
    even = all(px[y * side + x] == px[y * side + side - 1 - x] for y in range(side) for x in range(side // 2))
    w = side // 2 if even else side
    planes = bytes(px[y * side + x][c] for c in range(4) for y in range(side) for x in range(w))
    with open(GLOBE, "wb") as f:
        f.write(planes)
    print(f"start-globe.planes: {w} x {side} x 4, {len(planes)} bytes")


def main():
    write_rs()
    write_globe()
    if len(sys.argv) < 2:
        return
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    for name, fn in MARKS.items():
        for size in (24, 96):
            draw(fn, size).save(os.path.join(out, f"{name}-{size}.png"))


if __name__ == "__main__":
    main()
