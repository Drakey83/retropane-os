"""R511: the carousel's stage in both looks, designed together.

ui.md "Light and dark, from the start" (the owner, 2026-10-30): every
colour has a light and a dark value, every screen designed in both. The
carousel's mock-ups (R1-R5, 2026-12-04) were drawn dark only and the
owner's "Black stage" pick never had its light twin. This sheet draws the
OS's ring (Today and the seven pages, the real previews of each look) as
the 2700G draws it (`carousel_3d.py`'s quads, RGB565), the dark look as
built, beside three light stages:

- L1 white stage: the black stage mirrored in lightness (L1's rule),
  near-white in the same cool hue; the blue floor glow; far pages fading
  toward the stage (white), as the dark look's fade toward black; backs
  through frosted white glass; the focus glow in the light accent twin.
- L2 pearl stage (the owner's pick, 2026-12-05): a light grey, darker
  toward the floor, so the floor and the reflections read; the rest as
  L1. Built: `rp_ring::Look::LIGHT`.
- L3 frosted wallpaper: the wallpaper under the light look's frosted veil
  (ui.md: "a light veil over the wallpaper instead of a dark one"), the
  light twin of the smoked-wallpaper option.

    cargo xtask ui-preview
    python tools/mockups/carousel_light.py
"""
import importlib.util
import pathlib

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
spec = importlib.util.spec_from_file_location('c3', root / 'tools/mockups/carousel_3d.py')
c3 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(c3)

src = root / 'target/ui-preview'
out_dir = root / 'docs/design/mockups/ring'
W, H, TOP, FOOT, VW, VH = c3.W, c3.H, c3.TOP, c3.FOOT, c3.VW, c3.VH

# The OS's ring: Today, then the seven pages (rp_app::system::RING_PAGES).
NAMES = ['01-today', 'ring-2-games', 'ring-3-applications', 'ring-4-music',
         'ring-5-videos', 'ring-6-pictures', 'ring-7-agenda', 'ring-8-system']

DARK_STAGE = (4, 6, 10)
WHITE_STAGE = (243, 245, 249)          # L1: 0x04060A mirrored in lightness
PEARL_TOP, PEARL_FLOOR = (232, 236, 242), (196, 204, 216)
GLOW_BLUE = (51, 119, 221)             # the glow (an accent: kept)
HALO_DARK = (102, 187, 255)            # the focus glow
HALO_LIGHT = (67, 125, 171)            # its light twin (look_color)
BACK_DARK = (10, 30, 70)               # a page's back: dark glass
BACK_LIGHT = (236, 241, 248)           # frosted white glass


def pages(dark):
    out = []
    for n in NAMES:
        p = src / f'{n}{"-dark" if dark else ""}.png'
        if not p.exists():
            p = src / f'{n}.png'
        out.append(Image.open(p).convert('RGB').crop((0, TOP, W, FOOT)))
    return out


def bars(dark):
    p = src / f'01-today{"-dark" if dark else ""}.png'
    if not p.exists():
        p = src / '01-today.png'
    shot = Image.open(p).convert('RGB')
    return shot.crop((0, 0, W, TOP)), shot.crop((0, FOOT, W, H))


def floor_ellipse(cam):
    cx, cy, _ = cam.project([0, -c3.PH / 2, 0])
    rx = abs(cam.project([c3.APOTHEM * 1.3, -c3.PH / 2, 0])[0] - cx)
    ry = max(14, abs(cam.project([0, -c3.PH / 2, c3.APOTHEM * 1.3])[1] - cy))
    return cx, cy, rx, ry


def stage(kind, pgs, cam):
    if kind == 'dark':
        bg = Image.new('RGBA', (W, H), DARK_STAGE + (255,))
        strength = 120
    elif kind == 'white':
        bg = Image.new('RGBA', (W, H), WHITE_STAGE + (255,))
        strength = 70
    elif kind == 'pearl':
        # As built (rp_ring::Look::LIGHT): shaded from the view's top to
        # the floor glow's far edge, the floor's colour below it.
        g = c3.APOTHEM * 1.5
        cy = cam.project([0, -c3.PH / 2, -g])[1]
        t = np.clip((np.arange(H) - TOP) / max(cy - TOP, 1), 0, 1)[:, None]
        col = np.array(PEARL_TOP) * (1 - t) + np.array(PEARL_FLOOR) * t
        arr = np.repeat(col[:, None, :], W, axis=1).astype(np.uint8)
        bg = Image.fromarray(arr).convert('RGBA')
        strength = 128
    else:  # frosted wallpaper: the home page blurred under a light veil
        wall = pgs[0].resize((W // 8, VH // 8), Image.BOX).resize((W, VH), Image.BILINEAR)
        wall = wall.filter(ImageFilter.GaussianBlur(6))
        arr = np.asarray(wall).astype(np.float32) * 0.35 + 255 * 0.65
        bg = Image.new('RGBA', (W, H), WHITE_STAGE + (255,))
        bg.paste(Image.fromarray(arr.astype(np.uint8)).convert('RGBA'), (0, TOP))
        strength = 70
    glow = Image.new('L', (W, H), 0)
    cx, cy, rx, ry = floor_ellipse(cam)
    ImageDraw.Draw(glow).ellipse((cx - rx, cy - ry, cx + rx, cy + ry), fill=strength)
    glow = glow.filter(ImageFilter.GaussianBlur(40))
    blue = Image.new('RGBA', (W, H), GLOW_BLUE + (255,))
    return Image.composite(blue, bg, glow)


def toward(img, colour, k):
    """`img` faded `k` (0..1) toward `colour`: the depth fade toward the
    stage (the 2700G: a stage-coloured quad blended over the page)."""
    if k <= 0:
        return img
    return Image.blend(img, Image.new('RGB', img.size, colour), min(k, 1.0))


def render(kind, pgs, cam, spin, focus, bar):
    light = kind != 'dark'
    canvas = stage(kind, pgs, cam)
    fade_to = DARK_STAGE if not light else (PEARL_TOP if kind == 'pearl' else WHITE_STAGE)
    quads = []
    for i in range(len(pgs)):
        c, u, n = c3.page_frame(i, spin)
        to_cam = cam.eye - c
        facing = (n @ to_cam) / np.linalg.norm(to_cam)
        z = (c - cam.eye) @ cam.f
        quads.append((z, i, c, u, facing))
    quads.sort(key=lambda q: -q[0])
    near_z = min(q[0] for q in quads)
    far_z = max(q[0] for q in quads)
    for z, i, c, u, facing in quads:
        if facing <= 0.05:
            continue
        top = [c - u * c3.PW / 2 + [0, -c3.PH / 2, 0], c + u * c3.PW / 2 + [0, -c3.PH / 2, 0]]
        bot = [c + u * c3.PW / 2 + [0, -c3.PH / 2 - c3.PH, 0],
               c - u * c3.PW / 2 + [0, -c3.PH / 2 - c3.PH, 0]]
        corners = [cam.project(p)[:2] for p in top + bot]
        fade = 0.55 * (z - near_z) / max(far_z - near_z, 1e-6)
        tex = pgs[i].transpose(Image.FLIP_TOP_BOTTOM)
        if light:
            c3.draw_quad(canvas, toward(tex, fade_to, fade + 0.25 * (1 - facing)), corners,
                         alpha=c3.FADE)
        else:
            c3.draw_quad(canvas, tex, corners, shade=(1 - fade) * facing, alpha=c3.FADE)
    for z, i, c, u, facing in quads:
        tl = c - u * c3.PW / 2 + [0, c3.PH / 2, 0]
        tr = c + u * c3.PW / 2 + [0, c3.PH / 2, 0]
        br = c + u * c3.PW / 2 + [0, -c3.PH / 2, 0]
        bl = c - u * c3.PW / 2 + [0, -c3.PH / 2, 0]
        fade = 0.55 * (z - near_z) / max(far_z - near_z, 1e-6)
        if facing > 0:
            corners = [cam.project(p)[:2] for p in (tl, tr, br, bl)]
            if light:
                # The angle's shading kept (a page turned away is lit
                # less), the depth fade toward the stage.
                lit = 0.35 + 0.65 * facing
                tex = Image.eval(pgs[i], lambda v, l=lit: int(v * (0.6 + 0.4 * l)))
                c3.draw_quad(canvas, toward(tex, fade_to, fade), corners)
            else:
                c3.draw_quad(canvas, pgs[i], corners, shade=(1 - fade) * (0.35 + 0.65 * facing))
            if focus == i:
                halo(canvas, corners, HALO_LIGHT if light else HALO_DARK)
        else:
            corners = [cam.project(p)[:2] for p in (tr, tl, bl, br)]
            if light:
                back = Image.blend(pgs[i], Image.new('RGB', pgs[i].size, BACK_LIGHT), 0.6)
                c3.draw_quad(canvas, toward(back, fade_to, fade), corners)
            else:
                back = Image.blend(pgs[i], Image.new('RGB', pgs[i].size, BACK_DARK), 0.45)
                c3.draw_quad(canvas, back, corners, shade=0.7 * (1 - fade))
    canvas.paste(bar[0], (0, 0))
    canvas.paste(bar[1], (0, FOOT))
    out = np.asarray(canvas.convert('RGB')).copy()
    out[..., 0] &= 0xF8
    out[..., 1] &= 0xFC
    out[..., 2] &= 0xF8
    return Image.fromarray(out)


def halo(canvas, corners, colour):
    mask = Image.new('L', (W, H), 0)
    ImageDraw.Draw(mask).polygon([tuple(p) for p in corners], outline=255, width=10)
    mask = mask.filter(ImageFilter.GaussianBlur(7))
    inner = Image.new('L', (W, H), 0)
    ImageDraw.Draw(inner).polygon([tuple(p) for p in corners], fill=255)
    mask = Image.fromarray(np.minimum(np.asarray(mask), 255 - np.asarray(inner)))
    canvas.alpha_composite(Image.composite(Image.new('RGBA', (W, H), colour + (255,)),
                                           Image.new('RGBA', (W, H), (0, 0, 0, 0)), mask))


def label(img, text):
    d = ImageDraw.Draw(img)
    try:
        f = ImageFont.truetype('segoeuib.ttf', 20)
    except OSError:
        f = ImageFont.load_default()
    d.rectangle((0, 0, W, 30), fill=(255, 255, 255))
    d.text((10, 4), text, fill=(20, 20, 20), font=f)
    return img


def main():
    out_dir.mkdir(parents=True, exist_ok=True)
    dark, light = pages(True), pages(False)
    cams = [('overview', c3.overview_camera(), 0.0), ('level', c3.level_camera(0.6), 1.0)]
    looks = [('dark', 'Dark (as built: black stage)'), ('white', 'L1 white stage'),
             ('pearl', 'L2 pearl stage (picked)'), ('frost', 'L3 frosted wallpaper')]
    rows = []
    for cname, cam, spin in cams:
        row = []
        for kind, title in looks:
            pg = dark if kind == 'dark' else light
            img = render(kind, pg, cam, spin, round(spin) % len(pg), bars(kind == 'dark'))
            img.save(out_dir / f'stage-{kind}-{cname}.png')
            row.append(label(img.copy(), title))
        rows.append(row)
    gap = 12
    sheet = Image.new('RGB', (4 * W + 3 * gap, 2 * H + gap), (255, 255, 255))
    for r, row in enumerate(rows):
        for k, img in enumerate(row):
            sheet.paste(img, (k * (W + gap), r * (H + gap)))
    sheet.save(out_dir / 'stage-light-dark-sheet.jpg', quality=90)
    print('wrote', out_dir / 'stage-light-dark-sheet.jpg')


if __name__ == '__main__':
    main()
