"""The app opening's looks as frame strips and GIFs: none depends on
what was touched (the owner, 2026-12-05).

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


def fade_over(base, top, k):
    """The plane mix: one alpha for the whole upper plane."""
    return Image.blend(base, top, max(0.0, min(1.0, k)))


def rise(t):
    """1: the app comes up from 92% in the middle as it fades in
    (Windows' way for any window, however it was started)."""
    p = spring(t)
    s = lerp(0.92, 1.0, p)
    l, tp = W / 2 * (1 - s), H / 2 * (1 - s)
    return quad(home, app, rect(l, tp, W - l, H - tp), alpha=min(1.0, p / 0.6))


def side(t):
    """2: the app slides in whole from the right edge (Android's default
    for a new task: 105% to 0)."""
    p = spring(t)
    out = dim(home, 1.0 - 0.3 * p)
    out.paste(app, (int(round(W * (1 - p))), 0))
    return out


def lift(t):
    """3: the app comes up a short way from below as it fades in."""
    p = spring(t)
    under = Image.new('RGB', (W, H))
    under.paste(home, (0, 0))
    moved = home.copy()
    moved.paste(app, (0, int(round(96 * (1 - p)))))
    return fade_over(home, moved, p / 0.6)


def depth(t):
    """4: the home screen sinks back and dims; the app comes forward from
    106% as it fades in."""
    p = spring(t)
    hs = lerp(1.0, 0.94, p)
    hl, ht = W / 2 * (1 - hs), H / 2 * (1 - hs)
    back = quad(Image.new('RGB', (W, H)), dim(home, 1.0 - 0.5 * p), rect(hl, ht, W - hl, H - ht))
    s = lerp(1.06, 1.0, p)
    l, tp = W / 2 * (1 - s), H / 2 * (1 - s)
    front = quad(back, app, rect(l, tp, W - l, H - tp))
    return fade_over(back, front, p / 0.6)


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
    ('1', 'Rise: comes up from 92% in the middle, fading in', rise),
    ('2', 'Slide: comes in whole from the right edge', side),
    ('3', 'Lift: comes up a short way from below, fading in', lift),
    ('4', 'Depth: home sinks back and dims, the app comes forward', depth),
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
    d.text((pad, 14), 'Opening an app, the same from anywhere (Start menu, button, icon, card): '
           'four looks, a quarter of a second each', font=font(24), fill=(240, 240, 240))
    y = 60
    for tag, name, fn, times in rows:
        d.text((pad, y + 8), f'{tag}   {name}', font=font(22), fill=(150, 200, 255))
        y += head
        for i, t in enumerate(times):
            x = pad + i * (fw + pad)
            s.paste(fn(t).resize((fw, fh), Image.LANCZOS), (x, y))
            d.text((x + 2, y + fh + 2), f'{t} ms', font=font(16), fill=(190, 190, 190))
        y += fh + 26 + pad
    s.save(OUT + 'app-opening-anywhere.jpg', quality=90)
    s.resize((sw // 2, sh // 2), Image.LANCZOS).save(OUT + 'app-opening-anywhere-half.jpg', quality=88)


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
gif('app-opening-anywhere.gif', [fn for _, _, fn in LOOKS])
gif('app-opening-anywhere-slow.gif', [fn for _, _, fn in LOOKS], slow=4)
print('ok')
