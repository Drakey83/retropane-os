"""SPB-3c2: the carousel to the owner's reference shots (2026-12-04).

The owner's eight pages (Today, Games, Applications, Music, Videos,
Pictures, Agenda, System) on the ring, drawn as SPB Shell 3D's own shots
show it (docs/design/spb-pages.md "The owner's reference shots"): each
page a glass panel with its name on a tab above it and its own colour on
its frame; the panels see-through, the far ones seen from behind with
their names mirrored; a mirror floor; the dock under the ring (the page
dots and a home mark; Back, the carousel button, the grid of pages); the
black stage the owner picked.

Drawn as the 2700G will (the probe's CR1-CR4 proved each part): each
panel one projective quad of its face picture (the page with its frame
and tab, made once when the page changes), its reflection one more, the
glow on the floor opaque (blended over the stage beforehand, CR4), the
panels blended at their glass's alpha, painter's order, RGB565 out.

    cargo xtask ui-preview                      (Today and Games)
    RP_PREVIEW_ONLY=ring- cargo xtask ui-preview (the six new pages)
    python tools/mockups/carousel_ring.py
"""
import math
import pathlib

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
pages = root / 'target/spb-pages'
out_dir = root / 'docs/design/mockups/ring'

W, H = 480, 640
TOP, FOOT = 36, 600
VW, VH = W, FOOT - TOP
DOCK = 74  # the dock's height above the shell's foot bar

# (picture, name on the tab, the page's colour: the app tints).
PAGES = [
    ('today', 'Today', (90, 160, 230)),
    ('games', 'Games', (160, 110, 230)),
    ('applications', 'Applications', (70, 190, 255)),
    ('music', 'Music', (60, 200, 180)),
    ('videos', 'Videos', (230, 110, 90)),
    ('pictures', 'Pictures', (230, 180, 80)),
    ('agenda', 'Agenda', (230, 170, 50)),
    ('system', 'System', (90, 200, 110)),
]
N = len(PAGES)
TAB = 46            # the name tab's band above the panel, in face pixels
FRAME = 7           # the coloured frame's width
GLASS = 0.9         # the panel's opacity: the pages behind show through
PW = 1.0
FH = VH + TAB       # the face picture's height
PH = PW * FH / VW
APOTHEM = 1.25 * PW / (2 * math.tan(math.pi / N))

try:
    FONT = ImageFont.truetype('seguisb.ttf', 24)
except OSError:
    FONT = ImageFont.truetype('arial.ttf', 26)


def face(name, title, colour, dark=True):
    """A page's face picture in SPB Shell 3D's panel, pushed with Aero: a
    brushed-metal header with the name pressed in, the page colour glowing
    up from the foot and in from the sides, a chrome rim, the page seen
    through the glass; RGBA. Made once a page change (one texture)."""
    page = Image.open(pages / f'{name}.png').convert('RGB').resize((W, VH))
    gr = 0.3 * colour[0] + 0.59 * colour[1] + 0.11 * colour[2]
    c = np.array([v + (gr - v) * 0.45 for v in colour], np.float32)
    a = np.asarray(page, np.float32)
    yy = np.linspace(0, 1, VH)[:, None]
    xx = np.linspace(-1, 1, W)[None, :]
    g = np.clip((yy - 0.8) / 0.2, 0, 1) ** 2 * 0.16 + np.clip(np.abs(xx) - 0.92, 0, 1) / 0.08 * 0.06
    a = a * (1 - g[..., None]) + c[None, None, :] * g[..., None] * 1.15
    panel = np.dstack([a.clip(0, 255), np.full((VH, W), 255 * GLASS)]).astype(np.uint8)
    img = Image.new('RGBA', (W, FH), (0, 0, 0, 0))
    img.paste(Image.fromarray(panel, 'RGBA'), (0, TAB))
    # The header: brushed metal (fine horizontal grain over a light-to-mid
    # ramp), its top edge bright, the page colour's line glowing under it.
    rng = np.random.default_rng(len(title))
    grain = rng.normal(0, 1, (TAB, W)).astype(np.float32)
    grain = np.asarray(Image.fromarray(((grain * 18) + 128).clip(0, 255).astype(np.uint8)).resize((W, TAB)).filter(ImageFilter.BoxBlur(0)), np.float32)
    grain = (np.asarray(Image.fromarray(grain.astype(np.uint8)).resize((W // 8, TAB)).resize((W, TAB), Image.BILINEAR), np.float32) - 128) * 0.6
    ramp = np.linspace(222, 150, TAB)[:, None] + grain
    ramp[TAB // 2:] -= 14
    metal = np.dstack([ramp, ramp + 3, ramp + 8, np.full((TAB, W), 255)]).clip(0, 255).astype(np.uint8)
    img.paste(Image.fromarray(metal, 'RGBA'), (0, 0))
    d = ImageDraw.Draw(img)
    d.line((0, 0, W, 0), fill=(255, 255, 255, 255), width=2)
    d.line((0, TAB - 2, W, TAB - 2), fill=tuple(int(v) for v in c) + (255,), width=2)
    d.line((0, TAB - 1, W, TAB - 1), fill=(10, 12, 16, 255), width=1)
    d.text((W // 2, TAB // 2 + 1), title, font=FONT, fill=(255, 255, 255, 200), anchor='mm')
    d.text((W // 2, TAB // 2 - 1), title, font=FONT, fill=(30, 36, 46, 255), anchor='mm')
    # The chrome rim.
    for k, v in enumerate((235, 170, 90)):
        d.rectangle((k, k, W - 1 - k, FH - 1 - k), outline=(v, v, v + 6, 255))
    d.rectangle((3, TAB, W - 4, FH - 4), outline=(255, 255, 255, 60), width=1)
    return img


def homography(src_pts, dst_pts):
    a, b = [], []
    for (x, y), (u, v) in zip(dst_pts, src_pts):
        a.append([x, y, 1, 0, 0, 0, -u * x, -u * y]); b.append(u)
        a.append([0, 0, 0, x, y, 1, -v * x, -v * y]); b.append(v)
    return np.linalg.solve(np.array(a, float), np.array(b, float)).tolist()


class Camera:
    def __init__(self, eye, target, focal):
        self.eye = np.array(eye, float)
        f = np.array(target, float) - self.eye
        self.f = f / np.linalg.norm(f)
        r = np.cross(self.f, [0, 1, 0])
        self.r = r / np.linalg.norm(r)
        self.u = np.cross(self.r, self.f)
        self.focal = focal

    def project(self, p):
        d = np.array(p, float) - self.eye
        z = d @ self.f
        return (VW / 2 + self.focal * (d @ self.r) / z,
                TOP + (VH - DOCK) / 2 - self.focal * (d @ self.u) / z, z)


def half(tex, px_w):
    """The full picture, or its half-size one under 0.6 of its width
    (the probe's rule: the row mode keeps two sizes, not a mip chain)."""
    if px_w < 0.6 * tex.width:
        return tex.resize((tex.width // 2, tex.height // 2), Image.BOX)
    return tex


def quad(canvas, tex, corners, shade=1.0, alpha=1.0, fade=None):
    xs = [c[0] for c in corners]
    t = half(tex, max(xs) - min(xs)).convert('RGBA')
    arr = np.asarray(t).astype(np.float32)
    arr[..., :3] *= shade
    arr[..., 3] *= alpha
    if fade is not None:
        arr[..., 3] *= np.linspace(fade, 0, arr.shape[0])[:, None]
    t = Image.fromarray(arr.clip(0, 255).astype(np.uint8), 'RGBA')
    tw, th = t.size
    coeffs = homography([(0, 0), (tw, 0), (tw, th), (0, th)], corners)
    canvas.alpha_composite(t.transform((W, H), Image.PERSPECTIVE, coeffs, Image.BILINEAR))


def frame_of(i, spin):
    th = (i - spin) * 2 * math.pi / N
    c = np.array([APOTHEM * math.sin(th), 0, APOTHEM * math.cos(th)])
    u = np.array([math.cos(th), 0, -math.sin(th)])
    n = np.array([math.sin(th), 0, math.cos(th)])
    return c, u, n


def stage(cam):
    """The black stage and the floor's blue glow (opaque, made once)."""
    bg = Image.new('RGBA', (W, H), (4, 6, 10, 255))
    glow = Image.new('L', (W, H), 0)
    cx, cy, _ = cam.project([0, -PH / 2, 0])
    rx = abs(cam.project([APOTHEM * 1.4, -PH / 2, 0])[0] - cx)
    ry = max(16, abs(cam.project([0, -PH / 2, APOTHEM * 1.4])[1] - cy))
    ImageDraw.Draw(glow).ellipse((cx - rx, cy - ry, cx + rx, cy + ry), fill=110)
    glow = glow.filter(ImageFilter.GaussianBlur(42))
    blue = Image.new('RGBA', (W, H), (40, 110, 210, 255))
    return Image.composite(blue, bg, glow)


def dock(canvas, spin):
    """SPB's dock: the page dots with a home mark; Back, the carousel
    button, the grid of pages; dark glass with a gloss."""
    d = ImageDraw.Draw(canvas)
    y0 = FOOT - DOCK
    d.rectangle((0, y0, W, FOOT), fill=(8, 10, 14, 255))
    d.line((0, y0, W, y0), fill=(70, 80, 96, 255))
    gap = 30
    x0 = W / 2 - gap * (N - 1) / 2
    near = round(spin) % N
    for k in range(N):
        x, y = x0 + k * gap, y0 + 14
        if k == 0:  # Today: the home mark
            col = (120, 190, 255, 255) if near == 0 else (200, 205, 215, 200)
            d.polygon([(x - 7, y + 1), (x, y - 7), (x + 7, y + 1)], fill=col)
            d.rectangle((x - 5, y + 1, x + 5, y + 7), fill=col)
            continue
        r = 5 if k == near else 3
        fill = (120, 190, 255, 255) if k == near else (200, 205, 215, 150)
        d.ellipse((x - r, y - r, x + r, y + r), fill=fill)
    by = y0 + 30
    # Back (left), the grid of pages (right): glass keys.
    for x in (12, W - 64):
        d.rounded_rectangle((x, by, x + 52, by + 38), radius=8, fill=(30, 36, 46, 255),
                            outline=(90, 100, 116, 255))
        d.rounded_rectangle((x + 3, by + 3, x + 49, by + 17), radius=6, fill=(60, 68, 82, 255))
    d.line((30, by + 19, 50, by + 19), fill=(220, 226, 234), width=3)
    d.polygon([(24, by + 19), (34, by + 11), (34, by + 27)], fill=(220, 226, 234))
    for gx in range(2):
        for gy in range(2):
            x, y = W - 50 + gx * 13, by + 8 + gy * 12
            d.rectangle((x, y, x + 9, y + 8), fill=(220, 226, 234))
    # The carousel button: Vista's glass orb in our blue, the ring's mark in it.
    cx, cy, r = W // 2, by + 18, 27
    size = 2 * r
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    dx, dy = (xx - r) / r, (yy - r) / r
    inside = dx * dx + dy * dy <= 1
    col = np.array((30, 110, 220), np.float32)
    shade = (0.5 + 0.5 * (dy + 1) / 2)[..., None] * col
    shade += (np.clip((dy - 0.2) / 0.8, 0, 1) ** 2 * 130)[..., None] * np.array([0.5, 0.9, 1.0])
    hl = np.clip(1 - ((dx / 0.72) ** 2 + ((dy + 0.5) / 0.4) ** 2), 0, 1) ** 0.6
    shade = shade * (1 - hl[..., None] * 0.7) + 255 * hl[..., None] * 0.7
    ball = Image.fromarray(np.dstack([shade.clip(0, 255), np.where(inside, 255, 0)]).astype(np.uint8), 'RGBA')
    halo = Image.new('RGBA', (size + 40, size + 40), (0, 0, 0, 0))
    ImageDraw.Draw(halo).ellipse((20, 20, 20 + size, 20 + size), fill=(90, 170, 255, 170))
    canvas.alpha_composite(halo.filter(ImageFilter.GaussianBlur(8)), (cx - r - 20, cy - r - 20))
    canvas.alpha_composite(ball, (cx - r, cy - r))
    d = ImageDraw.Draw(canvas)
    d.ellipse((cx - r, cy - r, cx + r, cy + r), outline=(10, 25, 60), width=1)
    for k in (-1, 0, 1):  # three panels on a ring
        x, y = cx + k * 11, cy + 2 + abs(k) * 2
        w = 6 if k == 0 else 4
        d.rectangle((x - w, y - 8 + abs(k), x + w, y + 8 - abs(k)), fill=(240, 246, 252), outline=(20, 50, 100))


def render(faces, cam, spin, focus=None, bars=None):
    canvas = stage(cam)
    items = []
    for i in range(N):
        c, u, n = frame_of(i, spin)
        to_cam = cam.eye - c
        facing = (n @ to_cam) / np.linalg.norm(to_cam)
        z = (c - cam.eye) @ cam.f
        if z > 0.08:
            items.append((z, i, c, u, facing))
    items.sort(key=lambda q: -q[0])
    near_z = min(q[0] for q in items); far_z = max(q[0] for q in items)
    floor = -PH / 2
    depth = lambda z: 1 - 0.5 * (z - near_z) / max(far_z - near_z, 1e-6)
    # The mirror floor: every page's reflection, far to near.
    for z, i, c, u, facing in items:
        tex = faces[i].transpose(Image.FLIP_TOP_BOTTOM)
        if facing <= 0:
            tex = tex.transpose(Image.FLIP_LEFT_RIGHT)
        tl = c - u * PW / 2 + [0, floor, 0]
        tr = c + u * PW / 2 + [0, floor, 0]
        br = c + u * PW / 2 + [0, floor - PH, 0]
        bl = c - u * PW / 2 + [0, floor - PH, 0]
        corners = [cam.project(p)[:2] for p in (tl, tr, br, bl)]
        quad(canvas, tex, corners, shade=0.75 * depth(z), alpha=1.0, fade=0.55)
    # The panels: backs seen through the glass (names mirrored), then fronts.
    for z, i, c, u, facing in items:
        tl = c - u * PW / 2 + [0, PH / 2, 0]
        tr = c + u * PW / 2 + [0, PH / 2, 0]
        br = c + u * PW / 2 + [0, -PH / 2, 0]
        bl = c - u * PW / 2 + [0, -PH / 2, 0]
        if facing > 0:
            corners = [cam.project(p)[:2] for p in (tl, tr, br, bl)]
            quad(canvas, faces[i], corners, shade=depth(z) * (0.45 + 0.55 * facing))
            if focus == i:
                glow(canvas, corners)
        else:
            corners = [cam.project(p)[:2] for p in (tr, tl, bl, br)]
            quad(canvas, faces[i], corners, shade=0.55 * depth(z), alpha=0.7)
    dock(canvas, spin)
    if bars is not None:
        canvas.paste(bars[0], (0, 0)); canvas.paste(bars[1], (0, FOOT))
    out = np.asarray(canvas.convert('RGB')).copy()
    out[..., 0] &= 0xF8; out[..., 1] &= 0xFC; out[..., 2] &= 0xF8  # RGB565
    return Image.fromarray(out)


def glow(canvas, corners):
    g = Image.new('L', (W, H), 0)
    ImageDraw.Draw(g).polygon([tuple(p) for p in corners], outline=255, width=6)
    g = g.filter(ImageFilter.GaussianBlur(6))
    arr = np.asarray(g, np.float32) / 255 * 1.6
    layer = np.zeros((H, W, 4), np.uint8)
    layer[..., 0], layer[..., 1], layer[..., 2] = 90, 170, 255
    layer[..., 3] = (arr.clip(0, 1) * 255).astype(np.uint8)
    canvas.alpha_composite(Image.fromarray(layer, 'RGBA'))


def level_camera(pull):
    """Level: pull 0 = the front panel's page fills the window exactly."""
    d = 1.0 / (1 - pull * 0.62) if pull < 1 else 2.5
    return Camera([0, -0.02, APOTHEM + d], [0, -0.02, 0], VW / PW)


def overview_camera(tilt_deg=34, dist=7.2):
    t = math.radians(tilt_deg)
    return Camera([0, dist * math.sin(t), dist * math.cos(t)], [0, -0.35, 0.3], VW * 1.25)


def spb_level(turn=0.0):
    """SPB's level view (the owner's shots 1-3): pulled back and a little
    above, the front panel about two thirds of the screen under its tab,
    its neighbours bending away, the back of the ring above it."""
    return Camera([0, 0.55, APOTHEM + 2.4], [0, 0.12, 0], VW * 1.32)


def lerp_cam(a, b, s):
    s = s * s * s * (s * (6 * s - 15) + 10)
    eye = a.eye + (b.eye - a.eye) * s
    tgt = (a.eye + a.f * 3) + ((b.eye + b.f * 3) - (a.eye + a.f * 3)) * s
    return Camera(eye, tgt, a.focal + (b.focal - a.focal) * s)


def bars_from():
    shot = Image.open(src / '01-today.png').convert('RGB')
    return shot.crop((0, 0, W, TOP)), shot.crop((0, FOOT, W, H))


def main():
    out_dir.mkdir(parents=True, exist_ok=True)
    faces = [face(n, t, c) for n, t, c in PAGES]
    bars = bars_from()
    ov = overview_camera()
    frames = {
        'carousel-k1-level': ('K1 level: Today, the ring behind',
                              render(faces, spb_level(), 0.0, bars=bars)),
        'carousel-k2-swipe': ('K2 a swipe: turning to Games',
                              render(faces, spb_level(), 0.38, bars=bars)),
        'carousel-k3-overview': ('K3 overview: Today in the glow',
                                 render(faces, ov, 0.0, focus=0, bars=bars)),
        'carousel-k4-spun': ('K4 overview spun to Music',
                             render(faces, ov, 3.0 - 0.15, focus=3, bars=bars)),
        'carousel-k5-swoop': ('K5 a tap: the swoop into Music',
                              render(faces, lerp_cam(ov, level_camera(0.0), 0.55), 3.0, focus=3, bars=bars)),
    }
    for name, (_, img) in frames.items():
        img.save(out_dir / f'{name}.png')
    seq = []
    for k in range(16):  # a swipe Today -> Games: drag, release, snap
        t = k / 15
        spin = 1 - (1 + 6 * t) * math.exp(-6 * t)
        seq.append(render(faces, lerp_cam(level_camera(0.0), spb_level(), math.sin(math.pi * min(1, t * 1.2))), spin, bars=bars))
    lv = level_camera(0.0)
    for k in range(12):  # the carousel button: up to the ring (0.4 s)
        seq.append(render(faces, lerp_cam(lv, ov, k / 11), 1.0, bars=bars))
    for k in range(18):  # a flick to Music
        t = k / 17
        spin = 1 + 2 * (1 - (1 + 5 * t) * math.exp(-5 * t)) / (1 - 6 * math.exp(-5))
        seq.append(render(faces, ov, spin, focus=3 if t > 0.8 else None, bars=bars))
    for k in range(12):  # a tap: the swoop into Music (0.4 s)
        s = k / 11
        seq.append(render(faces, lerp_cam(ov, lv, s), 3.0, focus=3 if s < 0.9 else None, bars=bars))
    seq += [seq[-1]] * 10
    small = [f.resize((300, 400), Image.LANCZOS).convert('P', palette=Image.ADAPTIVE, colors=128) for f in seq]
    small[0].save(out_dir / 'carousel-motion.gif', save_all=True, append_images=small[1:],
                  duration=33, loop=0, optimize=True)
    cols, s, cap, pad = 5, 0.6, 34, 12
    tw, th = int(W * s), int(H * s)
    sheet = Image.new('RGB', (cols * (tw + pad) + pad, th + cap + 2 * pad), (236, 239, 244))
    d = ImageDraw.Draw(sheet)
    font = ImageFont.truetype('arial.ttf', 14)
    for i, (name, (capt, img)) in enumerate(frames.items()):
        x = pad + i * (tw + pad)
        d.text((x, pad + 8), capt, fill=(20, 24, 30), font=font)
        sheet.paste(img.resize((tw, th), Image.LANCZOS), (x, pad + cap))
    sheet.save(out_dir / 'carousel-sheet.jpg', quality=88)
    print(out_dir / 'carousel-sheet.jpg', out_dir / 'carousel-motion.gif')


if __name__ == '__main__':
    main()
