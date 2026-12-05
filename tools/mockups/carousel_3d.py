"""R491: the 3D carousel's mock-ups, drawn from the real pages.

SPB Mobile Shell's carousel, as measured from its own demo video (SPB Shell
3D, spbsoftware, frames 25-32 s) and the 3.0/3.5 reviews: every page is the
live screen itself on a ring; a button lifts the camera up and back to an
elevated view of the whole ring (about 1 s); a drag spins the ring under the
finger with momentum; a tap swoops the camera down into a page until it
fills the screen (about 1 s). At rest in 3.5 the camera is level and the
neighbours stand turned at both edges.

This script draws that the way the X51v's 2700G (an MBX Lite) will: each page
one texture of its last-drawn picture, each page and each floor reflection
one projective textured quad, bilinear filtering on a mip level picked by the
quad's size on screen (the MBX mipmaps), painter's order far to near, depth
dimming as a vertex colour, and the result cut to RGB565. Nothing here the
2700G can't draw: about 17 quads a frame.

    cargo xtask ui-preview            (the pages: target/ui-preview)
    python tools/mockups/carousel_3d.py
"""
import math
import pathlib

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
out_dir = root / 'docs/design/mockups/games'

W, H = 480, 640
TOP, FOOT = 36, 600  # the shell's bars stay; the ring lives between them
VW, VH = W, FOOT - TOP

# The ring's pages, in order: Modern's views, the apps, and the Games page.
PAGES = [
    '01-today', '06-weather-now', '07-weather-hourly', '09-weather-10day',
    '20-weather-radar', 'v2-calendar-agenda', 'v2-tasks-home', 'games-s1-page',
]
N = len(PAGES)
PW = 1.0
PH = PW * VH / VW
# SPB spaced its pages with gaps between them, so the ring reads as pages
# (and the back ones show through); 1.3 x the edge-to-edge radius.
APOTHEM = 1.3 * PW / (2 * math.tan(math.pi / N))


def load_pages(dark):
    pages = []
    for name in PAGES:
        p = src / f'{name}{"-dark" if dark else ""}.png'
        if not p.exists():
            p = src / f'{name}.png'
        pages.append(Image.open(p).convert('RGB').crop((0, TOP, W, FOOT)))
    return pages


def homography(src_pts, dst_pts):
    """The 8 coefficients PIL wants: output pixel -> texture texel."""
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
                TOP + VH / 2 - self.focal * (d @ self.u) / z, z)


def mip(tex, px_w):
    """The MBX's mip chain: the level nearest the quad's size on screen."""
    level = max(0, int(math.log2(max(1.0, tex.width / max(px_w, 1)))))
    for _ in range(level):
        tex = tex.resize((max(1, tex.width // 2), max(1, tex.height // 2)), Image.BOX)
    return tex


def draw_quad(canvas, tex, corners, shade=1.0, alpha=None):
    """One projective textured quad: corners TL, TR, BR, BL on screen."""
    xs = [c[0] for c in corners]; ys = [c[1] for c in corners]
    px_w = max(xs) - min(xs)
    t = mip(tex, px_w)
    tw, th = t.size
    rgba = t.convert('RGBA')
    if shade != 1.0:
        arr = np.asarray(rgba).astype(np.float32)
        arr[..., :3] *= shade
        rgba = Image.fromarray(arr.clip(0, 255).astype(np.uint8), 'RGBA')
    if alpha is not None:
        a = np.asarray(alpha.resize((tw, th)), np.float32) / 255
        arr = np.asarray(rgba).astype(np.float32)
        arr[..., 3] = 255 * a
        rgba = Image.fromarray(arr.astype(np.uint8), 'RGBA')
    coeffs = homography([(0, 0), (tw, 0), (tw, th), (0, th)], corners)
    warped = rgba.transform((W, H), Image.PERSPECTIVE, coeffs, Image.BILINEAR)
    canvas.alpha_composite(warped)


def fade_mask(strength=0.42, length=0.55):
    """The floor reflection's fade, top (at the page's foot) to clear."""
    g = np.linspace(strength, 0, int(256 * length))
    col = np.zeros(256); col[:len(g)] = g
    return Image.fromarray((np.tile(col[:, None], (1, 16)) * 255).astype(np.uint8), 'L')


FADE = fade_mask()


def page_frame(i, spin):
    """Page i's centre and its right-pointing edge on the ring."""
    th = (i - spin) * 2 * math.pi / N
    c = np.array([APOTHEM * math.sin(th), 0, APOTHEM * math.cos(th)])
    u = np.array([math.cos(th), 0, -math.sin(th)])
    n = np.array([math.sin(th), 0, math.cos(th)])
    return c, u, n


def stage(kind, pages, cam):
    if kind == 'black':
        bg = Image.new('RGBA', (W, H), (4, 6, 10, 255))
        # SPB's glowing floor: a soft ellipse under the ring.
        glow = Image.new('L', (W, H), 0)
        cx, cy, _ = cam.project([0, -PH / 2, 0])
        rx = abs(cam.project([APOTHEM * 1.3, -PH / 2, 0])[0] - cx)
        ry = max(14, abs(cam.project([0, -PH / 2, APOTHEM * 1.3])[1] - cy))
        ImageDraw.Draw(glow).ellipse((cx - rx, cy - ry, cx + rx, cy + ry), fill=120)
        glow = glow.filter(ImageFilter.GaussianBlur(40))
        blue = Image.new('RGBA', (W, H), (40, 110, 210, 255))
        bg = Image.composite(blue, bg, glow)
        return bg
    # Our wallpaper, smoked: the home page blurred and darkened behind the ring.
    wall = pages[0].resize((W // 8, VH // 8), Image.BOX).resize((W, VH), Image.BILINEAR)
    wall = wall.filter(ImageFilter.GaussianBlur(6))
    arr = (np.asarray(wall).astype(np.float32) * 0.35).astype(np.uint8)
    bg = Image.new('RGBA', (W, H), (0, 0, 0, 255))
    bg.paste(Image.fromarray(arr).convert('RGBA'), (0, TOP))
    return bg


def render(pages, cam, spin, kind='black', focus=None, bars=None, dots=None, glow_all=False):
    canvas = stage(kind, pages, cam)
    quads = []
    for i, tex in enumerate(pages):
        c, u, n = page_frame(i, spin)
        to_cam = cam.eye - c
        facing = (n @ to_cam) / np.linalg.norm(to_cam)
        z = (c - cam.eye) @ cam.f
        quads.append((z, i, c, u, facing))
    # Painter's order: far first (the 2700G's tiles make overdraw cheap).
    quads.sort(key=lambda q: -q[0])
    near_z = min(q[0] for q in quads); far_z = max(q[0] for q in quads)
    # Reflections first: the ring mirrored in the floor.
    for z, i, c, u, facing in quads:
        if facing <= 0.05:
            continue
        floor = -PH / 2
        tl = c - u * PW / 2 + [0, floor - PH / 2 - floor, 0]
        m = lambda p: [p[0], 2 * floor - p[1], p[2]]
        top = [c - u * PW / 2 + [0, -PH / 2, 0], c + u * PW / 2 + [0, -PH / 2, 0]]
        bot = [c + u * PW / 2 + [0, -PH / 2 - PH, 0], c - u * PW / 2 + [0, -PH / 2 - PH, 0]]
        corners = [cam.project(p)[:2] for p in top + bot]
        _ = tl, m
        depth = 1 - 0.55 * (z - near_z) / max(far_z - near_z, 1e-6)
        draw_quad(canvas, pages[i].transpose(Image.FLIP_TOP_BOTTOM), corners,
                  shade=depth * facing, alpha=FADE)
    for z, i, c, u, facing in quads:
        tl = c - u * PW / 2 + [0, PH / 2, 0]
        tr = c + u * PW / 2 + [0, PH / 2, 0]
        br = c + u * PW / 2 + [0, -PH / 2, 0]
        bl = c - u * PW / 2 + [0, -PH / 2, 0]
        depth = 1 - 0.55 * (z - near_z) / max(far_z - near_z, 1e-6)
        if facing > 0:
            corners = [cam.project(p)[:2] for p in (tl, tr, br, bl)]
            draw_quad(canvas, pages[i], corners, shade=depth * (0.35 + 0.65 * facing))
            if focus == i or glow_all:
                glow_outline(canvas, corners)
        else:
            # A page's back: the same texture seen through dark glass.
            corners = [cam.project(p)[:2] for p in (tr, tl, bl, br)]
            back = Image.blend(pages[i], Image.new('RGB', pages[i].size, (10, 30, 70)), 0.45)
            draw_quad(canvas, back, corners, shade=0.7 * depth)
    if dots is not None:
        draw_dots(canvas, dots)
    if bars is not None:
        canvas.paste(bars[0], (0, 0)); canvas.paste(bars[1], (0, FOOT))
    out = np.asarray(canvas.convert('RGB')).copy()
    out[..., 0] &= 0xF8; out[..., 1] &= 0xFC; out[..., 2] &= 0xF8  # RGB565
    return Image.fromarray(out)


def glow_outline(canvas, corners):
    """The blue glow (our selection, design-language.md) round the page."""
    g = Image.new('L', (W, H), 0)
    ImageDraw.Draw(g).polygon([tuple(p) for p in corners], outline=255, width=5)
    g = g.filter(ImageFilter.GaussianBlur(5))
    arr = np.asarray(g, np.float32) / 255 * 1.6
    layer = np.zeros((H, W, 4), np.uint8)
    layer[..., 0], layer[..., 1], layer[..., 2] = 90, 170, 255
    layer[..., 3] = (arr.clip(0, 1) * 255).astype(np.uint8)
    canvas.alpha_composite(Image.fromarray(layer, 'RGBA'))
    ImageDraw.Draw(canvas).polygon([tuple(p) for p in corners], outline=(170, 215, 255, 255), width=2)


def draw_dots(canvas, spin):
    d = ImageDraw.Draw(canvas)
    gap = 14
    x0 = W / 2 - gap * (N - 1) / 2
    near = round(spin) % N
    for k in range(N):
        x = x0 + k * gap
        r = 4 if k == near else 3
        fill = (120, 190, 255, 255) if k == near else (200, 205, 215, 140)
        d.ellipse((x - r, FOOT - 16 - r, x + r, FOOT - 16 + r), fill=fill)


def level_camera(pull):
    """Level camera: pull 0 = the front page fills the window exactly."""
    d = 1.0 / (1 - pull * 0.6) if pull < 1 else 2.5
    focal = VW / PW  # the front page's width = the window at d = 1
    return Camera([0, 0, APOTHEM + d], [0, 0, 0], focal)


def overview_camera(tilt_deg=27, dist=4.7):
    t = math.radians(tilt_deg)
    eye = [0, dist * math.sin(t), dist * math.cos(t)]
    return Camera(eye, [0, -0.2, 0.25], VW * 1.2)


def lerp_cam(a, b, s):
    """The swoop: eye and focus eased on a curve (smootherstep)."""
    s = s * s * s * (s * (6 * s - 15) + 10)
    eye = a.eye + (b.eye - a.eye) * s
    ta = a.eye + a.f * 3; tb = b.eye + b.f * 3
    tgt = ta + (tb - ta) * s
    return Camera(eye, tgt, a.focal + (b.focal - a.focal) * s)


def bars_from(dark):
    shot = Image.open(src / f'01-today{"-dark" if dark else ""}.png'
                      if (src / f'01-today{"-dark" if dark else ""}.png').exists()
                      else src / '01-today.png').convert('RGB')
    return shot.crop((0, 0, W, TOP)), shot.crop((0, FOOT, W, H))


def label(img, text):
    img = img.copy()
    return img


def main():
    out_dir.mkdir(parents=True, exist_ok=True)
    pages = load_pages(dark=False)
    bars = bars_from(False)
    frames = {}
    # R1: at rest, level (SPB 3.5's look): Today full face, nothing turned.
    # R2: mid-drag between Today and Now, level, pulled back a little, the
    #     neighbours turned at both edges (image 3's look), the floor below.
    frames['carousel-r1-rest'] = render(pages, level_camera(0.55), 0.0, 'black', focus=0, bars=bars, dots=0)
    frames['carousel-r2-drag'] = render(pages, level_camera(0.28), 0.32, 'black', bars=bars, dots=0.32)
    frames['carousel-r2-drag-wall'] = render(pages, level_camera(0.28), 0.32, 'wall', bars=bars, dots=0.32)
    # R3: the overview: the camera up and back, the whole ring of real pages.
    ov = overview_camera()
    frames['carousel-r3-overview'] = render(pages, ov, 0.0, 'black', focus=0, bars=bars)
    frames['carousel-r3-overview-wall'] = render(pages, ov, 0.0, 'wall', focus=0, bars=bars)
    # R4: the overview spun to the Games page (D-pad right x1 from Tasks...).
    frames['carousel-r4-spun'] = render(pages, ov, 7.0 - 0.18, 'black', focus=7, bars=bars)
    # R5: the swoop into Games, mid-flight (a tap on its page).
    frames['carousel-r5-swoop'] = render(pages, lerp_cam(ov, level_camera(0.0), 0.55), 7.0, 'black', focus=7, bars=bars)
    for name, img in frames.items():
        img.save(src / f'{name}.png')
    # The motion, as the X51v would show it: drag, overview, spin, swoop.
    seq = []
    for k in range(16):  # a drag released, momentum, the snap (critically damped)
        t = k / 15
        spin = 1 - (1 + 6 * t) * math.exp(-6 * t)
        seq.append(render(pages, level_camera(0.28 * math.sin(math.pi * min(1, t * 1.2))), spin, 'black', bars=bars, dots=spin))
    lv = level_camera(0.0)
    for k in range(12):  # the button: up and back to the ring (0.4 s)
        s = k / 11
        seq.append(render(pages, lerp_cam(lv, ov, s), 1.0, 'black', bars=bars))
    for k in range(20):  # a flick: the ring spins, slows, snaps to Games
        t = k / 19
        spin = 1 + 6 * (1 - (1 + 5 * t) * math.exp(-5 * t)) / (1 - 6 * math.exp(-5))
        seq.append(render(pages, ov, spin, 'black', focus=round(spin) % N if t > 0.8 else None, bars=bars))
    for k in range(12):  # a tap on Games: the swoop down into it (0.4 s)
        s = k / 11
        seq.append(render(pages, lerp_cam(ov, lv, s), 7.0, 'black', focus=7 if s < 0.9 else None, bars=bars))
    seq += [seq[-1]] * 10
    small = [f.resize((300, 400), Image.LANCZOS).convert('P', palette=Image.ADAPTIVE, colors=96) for f in seq]
    small[0].save(out_dir / 'carousel-motion.gif', save_all=True, append_images=small[1:],
                  duration=33, loop=0, optimize=True)
    # The sheet.
    tiles = [
        ('carousel-r1-rest', 'R1 pages held: level, neighbours turned'),
        ('carousel-r2-drag', 'R2 a swipe: the ring under the finger'),
        ('carousel-r3-overview', 'R3 overview: the ring from above'),
        ('carousel-r4-spun', 'R4 overview spun to Games'),
        ('carousel-r5-swoop', 'R5 tap: the swoop into Games'),
        ('carousel-r2-drag-wall', 'R2 on our smoked wallpaper'),
        ('carousel-r3-overview-wall', 'R3 on our smoked wallpaper'),
    ]
    cols, s, cap, pad = 4, 0.6, 34, 12
    tw, th = int(W * s), int(H * s)
    rows = (len(tiles) + cols - 1) // cols
    sheet = Image.new('RGB', (cols * (tw + pad) + pad, rows * (th + cap + pad) + pad), (236, 239, 244))
    d = ImageDraw.Draw(sheet)
    font = ImageFont.truetype('arial.ttf', 16)
    for i, (name, capt) in enumerate(tiles):
        x = pad + (i % cols) * (tw + pad)
        y = pad + (i // cols) * (th + cap + pad)
        d.text((x, y + 8), capt, fill=(20, 24, 30), font=font)
        sheet.paste(frames[name].resize((tw, th), Image.LANCZOS), (x, y + cap))
    sheet.save(out_dir / 'carousel-sheet.jpg', quality=88)
    print(out_dir / 'carousel-sheet.jpg', out_dir / 'carousel-motion.gif')


if __name__ == '__main__':
    main()
