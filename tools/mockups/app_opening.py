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




# Calendar's Month <-> Week (the owner, 2026-12-05: "not a huge fan of the
# animation in calendar of week to month and month to week"). Only the body
# moves: the header above and the tabs below stay still.
month = Image.open(ROOT + '/target/ui-preview/v2-calendar-month-dark.png').convert('RGB')
week = Image.open(ROOT + '/target/ui-preview/v2-calendar-week-dark.png').convert('RGB')
BODY = (0, 112, W, 556)
BW, BH = W, BODY[3] - BODY[1]
ROW = (16, 58, 464, 104)  # the chosen week's row inside the month's body
mb, wb = month.crop(BODY), week.crop(BODY)


def body_quad(base, pic, l, t, r, b, alpha=1.0):
    """`pic` at a rectangle of the body, clipped to the body."""
    src = [(0, 0), (pic.width, 0), (pic.width, pic.height), (0, pic.height)]
    c = coeffs(rect(l, t, r, b), src)
    layer = pic.transform((BW, BH), Image.PERSPECTIVE, c, Image.BILINEAR)
    mask = Image.new('L', pic.size, int(255 * max(0.0, min(1.0, alpha)))).transform(
        (BW, BH), Image.PERSPECTIVE, c, Image.BILINEAR)
    out = base.copy()
    out.paste(layer, (0, 0), mask)
    return out


def framed(body):
    out = month.copy()
    out.paste(week.crop((0, 556, W, H)), (0, 556))  # the Week tab lit
    out.paste(body, (0, BODY[1]))
    return out


def scaled(s):
    return (BW / 2 * (1 - s), BH / 2 * (1 - s), BW - BW / 2 * (1 - s), BH - BH / 2 * (1 - s))


def cal_now(t):
    """Today's: two frames of capture, then the week grows out of its row."""
    u = min(1.0, max(0.0, (t - 60) / 180.0))
    p = 1 - (1 - u) ** 3
    if u <= 0:
        return framed(mb)
    l, tp, r, b = (lerp(s, d, p) for s, d in zip(ROW, (0, 0, BW, BH)))
    return framed(body_quad(mb, wb, l, tp, r, b))


def cal_part(t):
    """A: the month parts at the chosen week: the rows above slide up and
    away, the rows below slide down and away, the week's own row glides to
    the top and becomes the week's header; the hours are there under them."""
    p = spring(t)
    out = wb.copy()
    k = max(0.0, 1.0 - p / 0.85)
    row = mb.crop((0, ROW[1], BW, ROW[3]))
    y = int(round(lerp(ROW[1], 6, p)))
    out.paste(Image.blend(out.crop((0, y, BW, y + row.height)), row, k), (0, y))
    up = int(round(ROW[1] * p))
    if ROW[1] - up > 0:
        out.paste(mb.crop((0, up, BW, ROW[1])), (0, 0))
    down = int(round(lerp(ROW[3], BH, p)))
    if down < BH:
        out.paste(mb.crop((0, ROW[3], BW, ROW[3] + BH - down)), (0, down))
    return framed(out)


def cal_stretch(t):
    """B: the week's row stretches down to fill the page, pushing the other
    rows off the top and bottom, and its days turn into the week's columns."""
    p = spring(t)
    full = BH / (ROW[3] - ROW[1])
    sc = math.exp(p * math.log(full))
    rc = (ROW[1] + ROW[3]) / 2
    c = lerp(rc, BH / 2, p)
    top = c - rc * sc
    grown = body_quad(Image.new('RGB', (BW, BH)), mb, 0, top, BW, top + BH * sc)
    return framed(Image.blend(grown, wb, max(0.0, min(1.0, (p - 0.25) / 0.6))))


def cal_grow(t):
    """C: the week view grows out of the whole week's row (today's idea,
    without the wait, on the spring, the month dimming behind)."""
    p = spring(t)
    l, tp, r, b = (lerp(s, d, p) for s, d in zip((0, ROW[1], BW, ROW[3]), (0, 0, BW, BH)))
    return framed(body_quad(dim(mb, 1.0 - 0.5 * p), wb, l, tp, r, b, alpha=min(1.0, 0.35 + p)))


CAL = [
    ('A', "Part: the month opens at that week; its row rises to become the week's header", cal_part),
    ('B', "Stretch: the week's row stretches to fill the page and turns into the week", cal_stretch),
    ('C', "Grow: the week grows out of its whole row (today's idea, no wait, on the spring)", cal_grow),
]


def cal_sheet():
    fw, fh, pad, head = 240, 320, 14, 46
    rows = [('NOW', "Today's: a wait, then the week grows out of its row", cal_now,
             [0, 60, 100, 140, 190, 240])] + [(a, b, c, TIMES) for a, b, c in CAL]
    sw = pad + len(TIMES) * (fw + pad)
    sh = 60 + len(rows) * (head + fh + 26 + pad)
    s = Image.new('RGB', (sw, sh), (24, 26, 30))
    d = ImageDraw.Draw(s)
    d.text((pad, 14), 'Calendar, Month to Week from the place of the week itself (Week to Month: the same backwards, into its row)',
           font=font(24), fill=(240, 240, 240))
    y = 60
    for tag, name, fn, times in rows:
        d.text((pad, y + 8), f'{tag}   {name}', font=font(22), fill=(150, 200, 255))
        y += head
        for i, t in enumerate(times):
            x = pad + i * (fw + pad)
            s.paste(fn(t).resize((fw, fh), Image.LANCZOS), (x, y))
            d.text((x + 2, y + fh + 2), f'{t} ms', font=font(16), fill=(190, 190, 190))
        y += fh + 26 + pad
    s.save(OUT + 'calendar-week-place.jpg', quality=90)
    s.resize((sw // 2, sh // 2), Image.LANCZOS).save(OUT + 'calendar-week-place-half.jpg', quality=88)


if len(sys.argv) > 2 and sys.argv[2] == 'opening':
    sheet()
    gif('app-opening-anywhere.gif', [fn for _, _, fn in LOOKS])
    gif('app-opening-anywhere-slow.gif', [fn for _, _, fn in LOOKS], slow=4)
    print('ok')
if len(sys.argv) > 2 and sys.argv[2] == 'calendar':
    cal_sheet()
    _name = 'calendar-week-place'
    gif(_name + '.gif', [fn for _, _, fn in CAL])
    gif(_name + '-slow.gif', [fn for _, _, fn in CAL], slow=4)
    print('calendar ok')
