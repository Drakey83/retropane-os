"""R577: the ring follows the stylus every way (the owner, 2026-12-06:
"move your finger or stylus all around and it moves the cards around, up
should move the cards closer and down further away").

Motion mock-ups for the owner's eye, both looks designed together (ui.md),
drawn as the 2700G draws the ring (`carousel_light.py`'s quads, RGB565):
one stylus path (the white dot) that spins the ring sideways while it
brings it nearer (up) or sends it further (down), then lets go. Two ways
it may come to rest (the look choice docs/design/spb-pages.md "R577"
leaves to the owner):

- A: rests where it is let go (any nearness between the level view and
  the overview), the spin landing on a page.
- B: settles to the nearer of the two views (the level view or the
  overview), the spin landing on a page.

    cargo xtask ui-preview
    python tools/mockups/carousel_drag.py

Writes docs/design/mockups/ring/drag-{a,b}-{dark,light}.gif and
drag-sheet.jpg (key frames).
"""
import importlib.util
import math
import pathlib

import numpy as np
from PIL import Image, ImageDraw

root = pathlib.Path(__file__).resolve().parent.parent.parent
spec = importlib.util.spec_from_file_location('cl', root / 'tools/mockups/carousel_light.py')
cl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cl)
c3 = cl.c3
W, H = c3.W, c3.H
out_dir = root / 'docs/design/mockups/ring'

FPS = 20
LEVEL, OVERVIEW = c3.level_camera(0.0), c3.overview_camera()


def camera(near):
    """`near` 0 = the level view, 1 = the overview, linear in between (the
    built ring eases nothing under the stylus: it follows it)."""
    s = min(max(near, 0.0), 1.0)
    a, b = LEVEL, OVERVIEW
    eye = a.eye + (b.eye - a.eye) * s
    ta = a.eye + a.f * 3
    tb = b.eye + b.f * 3
    return c3.Camera(eye, ta + (tb - ta) * s, a.focal + (b.focal - a.focal) * s)


def page_px(near):
    """The front page's width on screen at `near`: the spin under the
    stylus is a page per that many pixels."""
    cam = camera(near)
    c, u, _ = c3.page_frame(0, 0.0)
    l = cam.project(c - u * c3.PW / 2)[0]
    r = cam.project(c + u * c3.PW / 2)[0]
    return max(abs(r - l), 40.0)


def path():
    """The stylus: (x, y) a frame while held, from the middle down and to
    the right (further, spinning), then up and to the left (nearer,
    spinning back past the start), then let go moving gently down and to
    the right (so A rests part way and B settles to the overview)."""
    pts = []
    keys = [(240, 300), (320, 385), (400, 470), (280, 360), (150, 250), (175, 290),
            (200, 330)]
    for (x0, y0), (x1, y1) in zip(keys, keys[1:]):
        for k in range(8):
            s = k / 8
            pts.append((x0 + (x1 - x0) * s, y0 + (y1 - y0) * s))
    pts.append(keys[-1])
    return pts


def frames(rest):
    """The drag's (near, spin, stylus) a frame, then the let-go's."""
    near, spin = 0.35, 0.0
    out = []
    p = path()
    for (x0, y0), (x1, y1) in zip(p, p[1:]):
        spin -= (x1 - x0) / page_px(near)
        near += (y1 - y0) / 420.0
        near = min(max(near, 0.0), 1.0)
        out.append((near, spin, (x1, y1)))
    # Let go: the last movement's speed runs on, critically damped (no
    # bounce) to a page and to the rest the variant chooses.
    (xa, ya), (xb, yb) = p[-2], p[-1]
    vs = -(xb - xa) / page_px(near)
    vn = (yb - ya) / 420.0
    free_spin = spin + vs * 4.0
    free_near = min(max(near + vn * 4.0, 0.0), 1.0)
    to_spin = round(free_spin)
    to_near = free_near if rest == 'a' else (0.0 if free_near < 0.5 else 1.0)
    n = int(0.45 * FPS)
    s0, n0 = spin, near
    for k in range(1, n + 1):
        t = k / n
        e = 1 - (1 + 6 * t) * math.exp(-6 * t)  # critically damped
        out.append((n0 + (to_near - n0) * e, s0 + (to_spin - s0) * e, None))
    for _ in range(int(0.6 * FPS)):
        out.append((to_near, float(to_spin), None))
    return out


def stylus(img, at):
    if at is None:
        return img
    d = ImageDraw.Draw(img)
    x, y = at
    d.ellipse((x - 9, y - 9, x + 9, y + 9), outline=(0, 0, 0), width=2)
    d.ellipse((x - 7, y - 7, x + 7, y + 7), fill=(255, 255, 255))
    return img


def main():
    out_dir.mkdir(parents=True, exist_ok=True)
    looks = [('dark', True), ('pearl', False)]
    sheet_rows = []
    for rest, title in [('a', 'A: rests where let go'), ('b', 'B: settles to level or overview')]:
        fr = frames(rest)
        for kind, dark in looks:
            pg = cl.pages(dark)
            bar = cl.bars(dark)
            imgs = []
            for near, spin, at in fr:
                n = len(pg)
                img = cl.render(kind, pg, camera(near), spin % n, round(spin) % n, bar)
                imgs.append(stylus(img, at))
            name = f'drag-{rest}-{"dark" if dark else "light"}.gif'
            imgs[0].save(out_dir / name, save_all=True, append_images=imgs[1:],
                         duration=1000 // FPS, loop=0)
            print('wrote', out_dir / name)
            picks = [imgs[i] for i in (0, 15, 31, len(path()) - 2, len(imgs) - 1)]
            sheet_rows.append([cl.label(p.copy(), f'{title}, {"dark" if dark else "light"}')
                               for p in picks])
    gap = 10
    cols = len(sheet_rows[0])
    sheet = Image.new('RGB', (cols * W + (cols - 1) * gap, len(sheet_rows) * (H + gap)),
                      (255, 255, 255))
    for r, row in enumerate(sheet_rows):
        for k, img in enumerate(row):
            sheet.paste(img, (k * (W + gap), r * (H + gap)))
    sheet.save(out_dir / 'drag-sheet.jpg', quality=88)
    print('wrote', out_dir / 'drag-sheet.jpg')


if __name__ == '__main__':
    main()
