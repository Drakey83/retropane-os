"""Ten app-backdrop styles, the colour choice and the Settings page, for
the owner's eye (2026-12-05). Concept sketches: see README.md.

    python solutions.py <output folder>
"""
import colorsys
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np
import field as m
import look as th
from PIL import Image, ImageDraw, ImageFont

d = sys.argv[1]
W, H = 480, 640
x, y = np.meshgrid(np.arange(W, dtype=float), np.arange(H, dtype=float))


def tintv(t):
    a = np.array([(t >> 16) & 255, (t >> 8) & 255, t & 255], float)
    g = a.mean()
    return np.clip(a + (a - g) * .75, 0, 255)


def font(sz, bold=False):
    try:
        return ImageFont.truetype('segoeuib.ttf' if bold else 'segoeui.ttf', sz)
    except OSError:
        return ImageFont.load_default()


def fall(tv, top=0.42, foot=0.08):
    f = (y / H)[..., None]
    return (tv * top + 8) * (1 - f) + (tv * foot + 3) * f


def aero(c, k=0.13):
    """The Aero light from the top left."""
    g = m.bell((x + 40) * .75, 260) * m.bell(y + 60, 250) / 256 / 256
    return c + (255 - c) * (g * k)[..., None]


def smooth_noise(seed, cells):
    """Value noise: a coarse random grid spread with a smooth blend."""
    r = np.random.default_rng(seed).uniform(0, 1, (cells[1] + 2, cells[0] + 2))
    gx, gy = x / W * cells[0], y / H * cells[1]
    x0, y0 = gx.astype(int), gy.astype(int)
    fx, fy = gx - x0, gy - y0
    fx, fy = (1 - np.cos(fx * np.pi)) / 2, (1 - np.cos(fy * np.pi)) / 2
    return (r[y0, x0] * (1 - fx) * (1 - fy) + r[y0, x0 + 1] * fx * (1 - fy)
            + r[y0 + 1, x0] * (1 - fx) * fy + r[y0 + 1, x0 + 1] * fx * fy)


def soft_ribbons(t):
    return m.exact(t, False, 'soft')


def stage(t):
    tv = tintv(t)
    c = np.zeros((H, W, 3)) + np.array([4, 5, 8.])
    glow = m.bell((x - W / 2) * 0.55, 260) * m.bell(y - H * 0.96, 95) / 256 / 256
    c += (tv * 0.9 - c) * np.minimum(glow * 0.62, 1)[..., None]
    top = m.bell((x - W / 2) * 0.5, 300) * m.bell(y + 40, 150) / 256 / 256
    c += (tv * 0.5 + 40 - c) * np.minimum(top * 0.35, 1)[..., None]
    return c


def metal(t):
    tv = tintv(t)
    rng = np.random.default_rng(7)
    lit = m.bell((x + 40) * .75, 260) * m.bell(y + 60, 250) / 256 / 256
    base = 38 + (1 - y / H) * 34 + lit * 40
    grain = rng.normal(0, 1, (H, W))
    k = np.ones(41) / 41
    grain = np.apply_along_axis(lambda v: np.convolve(v, k, mode='same'), 1, grain) * 26
    g = base + grain + np.sin((x * 0.9 + y * 0.55) / 70.0) * 6
    c = np.stack([g * 0.96, g * 0.98, g * 1.04], axis=2)
    return c + (tv - c) * 0.13


def weave(t):
    c = aero(fall(tintv(t), 0.16, 0.05) + 8, 0.14)
    p = 6
    u = ((x + y) % p < 1.0).astype(float)
    v = ((x - y) % p < 1.0).astype(float)
    c += (255 - c) * (u * 0.055)[..., None]
    c -= c * (v * 0.20)[..., None]
    return c


def solid(t):
    tv = tintv(t)
    g = tv.mean()
    return np.zeros((H, W, 3)) + (g + (tv - g) * 0.35) * 0.30 + 6


def falling_light(t):
    return aero(fall(tintv(t), 0.46, 0.05), 0.10)


def two_lights(t):
    tv = tintv(t)
    c = aero(fall(tv, 0.22, 0.06), 0.22)
    b = m.bell((x - W * 1.02) * 0.8, 300) * m.bell(y - H * 1.0, 300) / 256 / 256
    return c + (np.minimum(tv * 1.05 + 10, 255) - c) * np.minimum(b * 0.75, 1)[..., None]


def mist(t):
    tv = tintv(t)
    c = fall(tv, 0.30, 0.07)
    n = smooth_noise(11, (2, 3)) * 0.7 + smooth_noise(5, (3, 4)) * 0.3
    n = n * n * (3 - 2 * n) * (1 - y / H * 0.6)
    return aero(c + (np.minimum(tv * 0.95 + 28, 255) - c) * (n * 0.5)[..., None], 0.08)


def dusk(t):
    tv = tintv(t)
    c = fall(tv, 0.12, 0.04) + 4
    bow = ((x - W * 0.5) / W) ** 2 * 150
    band = m.bell(y - H * 0.66 - bow, 170) / 256 * (0.75 + 0.25 * m.bell(x - W * 0.55, 420) / 256)
    c += (np.minimum(tv * 1.0 + 12, 255) - c) * (band * 0.62)[..., None]
    low = np.clip((y - H * 0.72) / (H * 0.28), 0, 1)
    return c * (1 - low * 0.45)[..., None]


def spotlight(t):
    tv = tintv(t)
    c = np.zeros((H, W, 3)) + tv * 0.07 + 4
    pool = m.bell((x - W * 0.5) * 0.9, 330) * m.bell(y - H * 0.36, 300) / 256 / 256
    return c + (np.minimum(tv * 0.85 + 22, 255) - c) * (pool * 0.62)[..., None]


STYLES = [('Soft ribbons', soft_ribbons), ('The stage', stage), ('Brushed metal', metal),
          ('Fine weave', weave), ('Solid', solid), ('Falling light', falling_light),
          ('Two lights', two_lights), ('Mist', mist), ('Dusk', dusk), ('Spotlight', spotlight)]


def to565(c):
    """Cut to the screen's 16 bits with the device's own 4 x 4 matrix."""
    return m.show(m.bayer565(np.clip(c, 0, 255)))


TEXT = (244, 246, 248, 255)
DIM = (205, 211, 218, 255)
BAR = (235, 238, 242, 255)


def bars(dr, left='', right=''):
    dr.rectangle((0, 0, W, 26), fill=(0, 0, 0, 150))
    dr.text((8, 3), 'RetroPane', fill=BAR, font=font(15))
    dr.text((W - 52, 3), '9:41', fill=BAR, font=font(15))
    dr.rectangle((0, H - 44, W, H), fill=(0, 0, 0, 165))
    if left:
        dr.text((34, H - 33), left, fill=BAR, font=font(17))
    if right:
        dr.text((W - 96, H - 33), right, fill=BAR, font=font(17))


def card(dr, y0, h):
    dr.rounded_rectangle((14, y0, W - 14, y0 + h), 14, fill=(20, 24, 30, 150),
                         outline=(255, 255, 255, 70), width=1)
    dr.line((28, y0 + 1, W - 28, y0 + 1), fill=(255, 255, 255, 120), width=1)


def frame(bg):
    """An app's glass over the backdrop (drawn here, not by the X51v's renderer)."""
    im = bg.convert('RGBA')
    ov = Image.new('RGBA', (W, H), (0, 0, 0, 0))
    dr = ImageDraw.Draw(ov)
    bars(dr)
    dr.text((20, 40), 'Calendar', fill=TEXT, font=font(34, True))
    dr.text((22, 84), 'Friday, December 5', fill=DIM, font=font(16))
    for (y0, h) in ((122, 150), (286, 112), (412, 150)):
        card(dr, y0, h)
    dr.text((30, 134), 'Today', fill=DIM, font=font(15))
    dr.text((30, 158), 'Team lunch', fill=TEXT, font=font(22))
    dr.text((30, 190), '12:30 PM to 1:30 PM', fill=DIM, font=font(16))
    dr.text((30, 226), 'Dentist', fill=TEXT, font=font(22))
    dr.text((30, 298), 'This week', fill=DIM, font=font(15))
    dr.text((30, 324), '3 events, 2 tasks due', fill=TEXT, font=font(22))
    dr.text((30, 424), 'December', fill=DIM, font=font(15))
    for i in range(7):
        for j in range(3):
            dr.text((36 + i * 60, 452 + j * 34), str(1 + i + j * 7), fill=TEXT, font=font(18))
    for i, s in enumerate(('Day', 'Week', 'Month', 'Agenda')):
        dr.text((34 + i * 118, H - 33), s, fill=BAR if i else (127, 208, 255, 255), font=font(17))
    return Image.alpha_composite(im, ov).convert('RGB')


APPS = [('Calendar', 0xFFD9907E), ('Contacts', 0xFF74B1A7), ('Tasks', 0xFF749DD3),
        ('Notes', 0xFFD2B37B), ('Calculator', 0xFFD6A270), ('Weather', 0xFF7AADD3)]
# The general colour's swatches (drafts): muted, as the app tints are.
SWATCHES = [('Graphite', 0xFF8E96A0), ('Sky', 0xFF6FA8DC), ('Teal', 0xFF6DB3A8),
            ('Moss', 0xFF8DB37A), ('Amber', 0xFFD6A270), ('Clay', 0xFFD9907E),
            ('Rose', 0xFFCF8CA3), ('Violet', 0xFF9B8FD0)]
cal = th.theme(0xFFD9907E)
pad, lab = 12, 30
BG = (16, 16, 18)
INK = (232, 232, 236)

# Sheet 1: the ten styles, bare and under an app's glass.
bgs = [to565(f(cal)) for _, f in STYLES]
cols = 5
sheet = Image.new('RGB', (cols * (W + pad) + pad, 4 * (H + lab + pad) + pad), BG)
dr = ImageDraw.Draw(sheet)
for i, ((n, _), bg) in enumerate(zip(STYLES, bgs)):
    xx = pad + (i % cols) * (W + pad)
    yy = pad + (i // cols) * 2 * (H + lab + pad)
    dr.text((xx, yy), '%d  %s' % (i + 1, n), fill=INK, font=font(20))
    sheet.paste(bg, (xx, yy + lab))
    yy2 = yy + H + lab + pad
    dr.text((xx, yy2), "%d  under the app's glass" % (i + 1), fill=INK, font=font(20))
    sheet.paste(frame(bg), (xx, yy2 + lab))
sheet.save(d + '/app-backdrop-solutions.jpg', quality=92, subsampling=0)
half = sheet.resize((sheet.width // 2, sheet.height // 2), Image.LANCZOS)
half.save(d + '/app-backdrop-solutions-half.jpg', quality=92)

# Sheet 2: the colour. On: each app its own. Off: one colour, the swatches.
tw, thh = W // 2, H // 2


def thumb(t, style=soft_ribbons):
    return to565(style(th.theme(t))).resize((tw, thh), Image.LANCZOS)


s2 = Image.new('RGB', (8 * (tw + pad) + pad, 2 * (thh + 2 * lab + pad) + pad), BG)
d2 = ImageDraw.Draw(s2)
d2.text((pad, pad), '"A colour for each app" on: each app keeps its own (Soft ribbons shown)',
        fill=INK, font=font(20))
for i, (n, t) in enumerate(APPS):
    xx = pad + i * (tw + pad)
    s2.paste(thumb(t), (xx, pad + lab))
    d2.text((xx, pad + lab + thh + 2), n, fill=INK, font=font(17))
y2 = pad + thh + 2 * lab + pad
d2.text((pad, y2), 'Off: one colour for every app, picked from these, any hue, or matched to the wallpaper',
        fill=INK, font=font(20))
for i, (n, t) in enumerate(SWATCHES):
    xx = pad + i * (tw + pad)
    s2.paste(thumb(t), (xx, y2 + lab))
    d2.text((xx, y2 + lab + thh + 2), n, fill=INK, font=font(17))
s2.save(d + '/app-backdrop-colour.jpg', quality=92, subsampling=0)

# Sheet 3: Settings > App background (a sketch of the controls).
st = to565(falling_light(th.theme(0xFF8E96A0))).convert('RGBA')
ov = Image.new('RGBA', (W, H), (0, 0, 0, 0))
d3 = ImageDraw.Draw(ov)
bars(d3, 'Done', 'Cancel')
d3.text((20, 36), 'App background', fill=TEXT, font=font(30, True))
card(d3, 84, 268)
d3.text((28, 92), 'STYLE', fill=DIM, font=font(14))
spots = [(30 + (i % 5) * 86, 116 + (i // 5) * 118) for i in range(10)]
for i, (cx, cy) in enumerate(spots):
    d3.rounded_rectangle((cx - 3, cy - 3, cx + 78, cy + 103), 6,
                         outline=(127, 208, 255, 255) if i == 0 else (255, 255, 255, 50),
                         width=3 if i == 0 else 1)
card(d3, 362, 58)
d3.text((28, 378), 'A colour for each app', fill=TEXT, font=font(20))
d3.rounded_rectangle((W - 92, 376, W - 30, 406), 15, fill=(60, 66, 76, 255))
d3.ellipse((W - 90, 378, W - 64, 404), fill=(214, 219, 226, 255))
d3.text((W - 60, 381), 'Off', fill=DIM, font=font(14))
card(d3, 430, 158)
d3.text((28, 438), 'COLOUR', fill=DIM, font=font(14))
d3.rounded_rectangle((28, 462, 226, 500), 10, fill=(40, 46, 56, 255),
                     outline=(127, 208, 255, 255), width=2)
d3.text((44, 470), 'Match wallpaper', fill=TEXT, font=font(18))
for i, (n, t) in enumerate(SWATCHES):
    c = th.theme(t)
    tv = [(c >> 16) & 255, (c >> 8) & 255, c & 255]
    cx, cy = 240 + (i % 4) * 54, 462 + (i // 4) * 44
    d3.ellipse((cx, cy, cx + 38, cy + 38), fill=(int(tv[0]), int(tv[1]), int(tv[2]), 255),
               outline=(255, 255, 255, 90))
d3.text((28, 554), 'Any hue', fill=DIM, font=font(15))
for i in range(330):
    r, g, b = colorsys.hsv_to_rgb(i / 330, 0.45, 0.78)
    d3.line((110 + i, 556, 110 + i, 572), fill=(int(r * 255), int(g * 255), int(b * 255), 255))
d3.ellipse((110 + 190, 550, 110 + 218, 578), outline=(255, 255, 255, 255), width=3)
st = Image.alpha_composite(st, ov).convert('RGB')
for (cx, cy), b in zip(spots, bgs):
    st.paste(b.resize((76, 101), Image.LANCZOS), (cx, cy))
st.save(d + '/app-backdrop-settings.jpg', quality=93, subsampling=0)
print(sheet.size, s2.size, st.size)
