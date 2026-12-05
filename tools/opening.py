"""The app opening's three looks as frame strips and GIFs.

Composed on the PC from two stills by the X51v's renderer (ui-preview): the
home screen and Calendar. Each frame is what the 2700G's 3D core would
draw: one page picture as a bilinear quad over the home plane, the plane
mix (one global alpha) dimming or fading. The motion is rp-ring's spring.
"""
import math
import sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = sys.argv[1]
OUT = ROOT + '/docs/design/mockups/app-opening/'
W, H = 480, 640
home = Image.open(ROOT + '/target/ui-preview/05-home.png').convert('RGB')
app = Image.open(ROOT + '/target/ui-preview/app-calendar-home.png').convert('RGB')
OMEGA = 5.83 / 0.25
SRC = (16, 392, 464, 496)  # the Today card touched: left, top, right, bottom


def spring(t_ms):
    wt = OMEGA * t_ms / 1000.0
    return 1.0 - (1.0 + wt) * math.exp(-wt)


def coeffs(dst, src):
    """PIL's perspective coefficients mapping dst corners back to src."""
    a = []
    b = []
    for (x, y), (u, v) in zip(dst, src):
        a.append([x, y, 1, 0, 0, 0, -u * x, -u * y])
        a.append([0, 0, 0, x, y, 1, -v * x, -v * y])
        b += [u, v]
    return np.linalg.solve(np.array(a, float), np.array(b, float))


def quad(base, pic, corners, alpha=1.0):
    """`pic` drawn as a quad at `corners` (tl, tr, br, bl) over `base`."""
    src = [(0, 0), (pic.width, 0), (pic.width, pic.height), (0, pic.height)]
    c = coeffs(corners, src)
    layer = pic.convert('RGBA').transform((W, H), Image.PERSPECTIVE, c, Image.BILINEAR)
    mask = Image.new('L', pic.size, int(255 * alpha)).transform(
        (W, H), Image.PERSPECTIVE, c, Image.BILINEAR)
    out = base.copy()
    out.paste(layer.convert('RGB'), (0, 0), mask)
    return out


def dim(img, k):
    return Image.eval(img, lambda v: int(v * k))


def lerp(a, b, p):
    return a + (b - a) * p


def rect(l, t, r, b):
    return [(l, t), (r, t), (r, b), (l, b)]


def zoom(t):
    """A: the thing touched grows into the app (iOS's way, our spring)."""
    p = spring(t)
    l, tp, r, b = (lerp(s, d, p) for s, d in zip(SRC, (0, 0, W, H)))
    base = dim(home, 1.0 - 0.45 * p)
    # The touched card's own pixels first, the app's through them by 40%.
    k = min(1.0, p / 0.4)
    piece = home.crop(SRC).resize((W, H), Image.BILINEAR)
    pic = Image.blend(piece, app, k)
    return quad(base, pic, rect(l, tp, r, b))


def project(pts, cx, cy, d=900.0):
    return [(cx + (x - cx) * d / (d + z), cy + (y - cy) * d / (d + z)) for x, y, z in pts]


def tilt(t):
    """B: Vista's: from 90% with a slight tilt, fading in, in the middle."""
    p = spring(t)
    s = lerp(0.88, 1.0, p)
    ang = math.radians(lerp(14.0, 0.0, p))
    hw, hh = W / 2 * s, H / 2 * s
    pts = []
    for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
        y = sy * hh
        # Tilted about the bottom edge: the top leans away.
        dy = (y - hh)
        pts.append((W / 2 + sx * hw, H / 2 + hh + dy * math.cos(ang), -dy * math.sin(ang)))
    return quad(dim(home, 1.0 - 0.45 * p), app, project(pts, W / 2, H / 2), alpha=min(1.0, p / 0.7))


def swoop(t):
    """C: the ring's: a card swinging round from the touched side to face on."""
    p = spring(t)
    l, tp, r, b = (lerp(s, d, p) for s, d in zip(SRC, (0, 0, W, H)))
    ang = math.radians(lerp(62.0, 0.0, p))
    cx, cy = (l + r) / 2, (tp + b) / 2
    hw, hh = (r - l) / 2, (b - tp) / 2
    pts = []
    for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
        x = sx * hw
        pts.append((cx + x * math.cos(ang), cy + sy * hh, x * math.sin(ang) + 260.0 * (1 - p)))
    k = min(1.0, p / 0.4)
    piece = home.crop(SRC).resize((W, H), Image.BILINEAR)
    return quad(dim(home, 1.0 - 0.45 * p), Image.blend(piece, app, k), project(pts, W / 2, H / 2))


def today(t):
    """Today's, for comparison: a window uncovering the app, smoothstep,
    700 ms (the X51v's log: 642 to 1,008 ms), nothing for the first 100."""
    u = min(1.0, max(0.0, (t - 100) / 700.0))
    p = u * u * (3 - 2 * u)
    l, tp, r, b = (int(lerp(s, d, p)) for s, d in zip(SRC, (0, 0, W, H)))
    out = home.copy()
    if p > 0:
        out.paste(app.crop((l, tp, r, b)), (l, tp))
    return out


LOOKS = [
    ('A', 'Zoom: the card you touched grows into the app', zoom),
    ('B', 'Tilt and fade: the app leans up and fades in (Vista)', tilt),
    ('C', "Swoop: the card swings round to face you (the ring's turn)", swoop),
]
TIMES = [0, 33, 67, 100, 150, 250]


def font(n):
    for f in ('C:/Windows/Fonts/segoeui.ttf', 'C:/Windows/Fonts/arial.ttf'):
        try:
            return ImageFont.truetype(f, n)
        except OSError:
            pass
    return ImageFont.load_default()


def sheet():
    fw, fh, pad, head = 240, 320, 14, 46
    rows = [('NOW', "Today's: a window uncovers the app (about 0.7 to 1 s)", today,
             [0, 100, 250, 400, 600, 800])] + [(a, b, c, TIMES) for a, b, c in LOOKS]
    sw = pad + len(TIMES) * (fw + pad)
    sh = 60 + len(rows) * (head + fh + 26 + pad)
    s = Image.new('RGB', (sw, sh), (24, 26, 30))
    d = ImageDraw.Draw(s)
    d.text((pad, 14), 'Opening an app: three looks, each landing in a quarter of a second '
           '(closing is the same motion backwards)', font=font(24), fill=(240, 240, 240))
    y = 60
    for tag, name, fn, times in rows:
        d.text((pad, y + 8), f'{tag}   {name}', font=font(22), fill=(150, 200, 255))
        y += head
        for i, t in enumerate(times):
            x = pad + i * (fw + pad)
            s.paste(fn(t).resize((fw, fh), Image.LANCZOS), (x, y))
            d.text((x + 2, y + fh + 2), f'{t} ms', font=font(16), fill=(190, 190, 190))
        y += fh + 26 + pad
    s.save(OUT + 'app-opening-looks.jpg', quality=90)
    s.resize((sw // 2, sh // 2), Image.LANCZOS).save(OUT + 'app-opening-looks-half.jpg', quality=88)


def gif(name, fns, slow=1):
    """Real time at 50 frames a second (a GIF's fastest), held at each end,
    then back again (closing)."""
    step = 20
    ts = list(range(0, 420, step))
    seq = [0] * 30 + ts + [ts[-1]] * 40 + ts[::-1] + [0] * 10
    frames = []
    for t in seq:
        f = Image.new('RGB', (len(fns) * 248 - 8, 320), (24, 26, 30))
        for i, fn in enumerate(fns):
            f.paste(fn(t).resize((240, 320), Image.LANCZOS), (i * 248, 0))
        frames.append(f.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE))
    frames[0].save(OUT + name, save_all=True, append_images=frames[1:],
                   duration=step * slow, loop=0, optimize=False)


sheet()
gif('app-opening-looks.gif', [fn for _, _, fn in LOOKS])
gif('app-opening-looks-slow.gif', [fn for _, _, fn in LOOKS], slow=4)
print('ok')
