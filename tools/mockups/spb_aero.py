"""The ring's eight pages in SPB Mobile Shell's language, pushed with
XP / Vista / Aero glass (docs/design/spb-pages.md "SPB Mobile Shell's design
language and functions", the owner 2026-12-04).

Every element is one the X51v draws as the shell already does or as the
probe proved (CR1-CR4): the wallpaper blurred once when it changes (the
glass's backing, one texture); glass panels as that backing tinted, with a
sheen gradient and edge lines (the 2D engine's blends, the kit's glass);
the flip clock's tiles and digits from a picture atlas; the weather glyphs
are VClouds' pictures (the default pack); icons from the icon atlas;
reflections and perspective (cover flow, the photo stack) as 3D-core quads
(`Paint::Projected`, proven by CR1-CR4). Drawn at 2x and cut to RGB565.

    python tools/mockups/spb_aero.py   (writes target/spb-pages/*.png)
"""
import math
import pathlib

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
OUT = root / 'target/spb-pages'
S = 2                      # drawn at 2x, cut down
W, H = 480, 564            # a page: between the status bar and the foot
WALL = root / 'local/wallpapers/sunset/sunset.jpg'
ATLAS = root / 'docs/design/mockups/classic/icon-atlas.png'
VCLOUDS = root / 'assets/weather/vclouds'
FONTS = pathlib.Path('C:/Windows/Fonts')
NAMES = ["Calendar", "Tasks", "Notes", "Inbox", "Contacts", "Weather", "Browser",
         "Media", "Games", "Settings", "My Device", "Trash can", "Folder",
         "Documents folder", "Calculator", "File Explorer", "Programs", "Today",
         "Start:orb", "Clock & Alarms", "Pictures & Videos", "Webpage", "Help",
         "Search", "Themes & desktop", "Record", "Reader"]

BLUE = (90, 170, 255)


def mute(c, k=0.62):
    """Colour as a hint (the owner 2026-12-04: "hints of color is ok but
    dont make it look so kid like"): mixed toward its own grey, darkened."""
    g = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
    return tuple(int((v + (g - v) * k) * 0.92) for v in c)


def font(name, size):
    return ImageFont.truetype(str(FONTS / name), size * S)


F_LIGHT = lambda n: font('segoeuil.ttf', n)
F_UI = lambda n: font('segoeui.ttf', n)
F_SEMI = lambda n: font('seguisb.ttf', n)
F_BOLD = lambda n: font('segoeuib.ttf', n)
F_SYM = lambda n: font('seguisym.ttf', n)


def icon(name, size=64):
    atlas = Image.open(ATLAS).convert('RGBA')
    i = NAMES.index(name)
    return atlas.crop((i * 64, 0, i * 64 + 64, 64)).resize((size * S, size * S), Image.LANCZOS)


def weather_pic(n, w):
    im = Image.open(VCLOUDS / f'{n:02d}.png').convert('RGBA')
    return im.resize((w * S, int(w * S * im.height / im.width)), Image.LANCZOS)


class BlendDraw:
    """ImageDraw that blends see-through colours over the page (Pillow's
    own replaces an RGBA image's pixels, alpha and all)."""

    def __init__(self, page):
        self.page = page

    def __getattr__(self, name):
        def call(*a, **k):
            over = Image.new('RGBA', self.page.img.size, (0, 0, 0, 0))
            getattr(ImageDraw.Draw(over), name)(*a, **k)
            self.page.img.alpha_composite(over)
        return call


class Page:
    """A page being drawn: its picture at 2x and its blurred backing."""

    def __init__(self, wall=None, tint=None, dim=0.0):
        base = Image.open(wall or WALL).convert('RGB')
        bw, bh = base.size
        k = max(W * S / bw, (H + 36) * S / bh)
        base = base.resize((int(bw * k) + 1, int(bh * k) + 1), Image.LANCZOS)
        base = base.crop((0, 36 * S, W * S, (H + 36) * S))
        base = Image.blend(base, base.convert('L').convert('RGB'), 0.35)
        if tint is not None:
            base = Image.blend(base, Image.new('RGB', base.size, tint), 0.12)
        if dim:
            base = Image.blend(base, Image.new('RGB', base.size, (0, 0, 0)), dim)
        self.img = base.convert('RGBA')
        # The glass's backing: the wallpaper blurred once (made when the
        # wallpaper changes; on the X51v one texture, not a filter a frame).
        self.blur = base.filter(ImageFilter.GaussianBlur(14 * S)).convert('RGBA')

    @property
    def d(self):
        return BlendDraw(self)

    @d.setter
    def d(self, _):
        pass

    def r(self, x0, y0, x1, y1):
        return tuple(int(v * S) for v in (x0, y0, x1, y1))

    def glass(self, box, radius=14, tint=(20, 28, 44), alpha=150, glow=None, sheen=True):
        """Aero glass: the blurred backing, tinted, a diagonal sheen, a light
        inner edge, a dark outer edge, a soft shadow; `glow`: the page's
        colour rising from the foot (Shell 3D's)."""
        x0, y0, x1, y1 = self.r(*box)
        rad = radius * S
        mask = Image.new('L', self.img.size, 0)
        ImageDraw.Draw(mask).rounded_rectangle((x0, y0, x1, y1), rad, fill=255)
        shadow = Image.new('L', self.img.size, 0)
        ImageDraw.Draw(shadow).rounded_rectangle((x0 + 3 * S, y0 + 6 * S, x1 + 3 * S, y1 + 8 * S), rad, fill=150)
        shadow = shadow.filter(ImageFilter.GaussianBlur(7 * S))
        self.img = Image.composite(Image.new('RGBA', self.img.size, (0, 0, 0, 255)), self.img, shadow.point(lambda v: v * 0.7))
        body = Image.composite(self.blur, self.img, mask)
        tint_layer = Image.new('RGBA', self.img.size, tint + (alpha,))
        body.alpha_composite(Image.composite(tint_layer, Image.new('RGBA', self.img.size, (0, 0, 0, 0)), mask))
        if glow is not None:
            glow = mute(glow, 0.45)
            g = np.zeros((self.img.size[1], self.img.size[0]), np.float32)
            h = y1 - y0
            ramp = np.clip((np.arange(self.img.size[1]) - (y1 - h * 0.55)) / (h * 0.55), 0, 1) ** 1.6
            g[:] = ramp[:, None] * 0.22
            gl = Image.fromarray((g * 255).astype(np.uint8), 'L')
            gl = Image.composite(gl, Image.new('L', self.img.size, 0), mask)
            body = Image.composite(Image.new('RGBA', self.img.size, glow + (255,)), body, gl)
        if sheen:
            # Vista's window glass: soft diagonal light streaks of uneven
            # width across the panel, strongest near the top.
            hh, ww = self.img.size[1], self.img.size[0]
            yy, xx = np.mgrid[0:hh, 0:ww].astype(np.float32)
            u = (xx + yy * 0.55) / S
            streak = (np.clip(np.sin(u / 23.0), 0, 1) ** 6 * 0.6 + np.clip(np.sin(u / 9.0 + 1.3), 0, 1) ** 10 * 0.35
                      + np.clip(np.sin(u / 61.0 + 0.4), 0, 1) ** 4 * 0.5)
            fall = np.clip(1 - (yy - y0) / max(y1 - y0, 1) * 0.8, 0.15, 1)
            top = np.clip(1 - (yy - y0) / (S * 26.0), 0, 1) ** 2 * 0.35
            a = ((streak * 34 * fall) + top * 255).clip(0, 255).astype(np.uint8)
            sh = Image.composite(Image.fromarray(a, 'L'), Image.new('L', self.img.size, 0), mask)
            body = Image.composite(Image.new('RGBA', self.img.size, (255, 255, 255, 255)), body, sh)
        self.img = body
        # The chrome rim: a thin band lit at the top and bottom, dark between.
        ring = Image.new('L', self.img.size, 0)
        rd = ImageDraw.Draw(ring)
        rd.rounded_rectangle((x0, y0, x1, y1), rad, fill=255)
        rd.rounded_rectangle((x0 + 2 * S, y0 + 2 * S, x1 - 2 * S, y1 - 2 * S), max(rad - 2 * S, 1), fill=0)
        yv = np.arange(self.img.size[1], dtype=np.float32)
        t = np.clip((yv - y0) / max(y1 - y0, 1), 0, 1)
        chrome = 120 + 120 * np.abs(np.cos(t * np.pi * 1.5)) ** 2
        cimg = np.repeat(chrome[:, None], self.img.size[0], 1)
        cimg = np.dstack([cimg, cimg + 4, cimg + 10, np.full_like(cimg, 255)]).clip(0, 255).astype(np.uint8)
        self.img = Image.composite(Image.fromarray(cimg, 'RGBA'), self.img, ring.point(lambda v: int(v * 0.85)))
        self.d.rounded_rectangle((x0 - S, y0 - S, x1 + S, y1 + S), rad + S, outline=(0, 0, 0, 170), width=S)
        self.d.rounded_rectangle((x0 + 2 * S, y0 + 2 * S, x1 - 2 * S, y1 - 2 * S), rad - 2 * S, outline=(255, 255, 255, 55), width=S)
        if glow is not None:
            self.d.line((x0 + rad, y1 - S, x1 - rad, y1 - S), fill=glow + (230,), width=2 * S)

    def gel(self, box, colour=(40, 120, 230), radius=None, text=None, size=15, f=None):
        """XP Luna's gel capsule: a strong vertical gradient, a bright upper
        half, a glow line under."""
        x0, y0, x1, y1 = self.r(*box)
        rad = (radius if radius is not None else min(8, (box[3] - box[1]) / 2)) * S
        h, w = y1 - y0, x1 - x0
        hint = np.array(mute(colour, 0.35), np.float32)
        t = np.linspace(0, 1, h)[:, None, None]
        base = np.array((26, 29, 34), np.float32)
        col = base + (hint - base) * (np.clip((t - 0.45) / 0.55, 0, 1) ** 1.4 * 0.75)
        col = col + 255 * np.where(t < 0.5, 0.42 - t * 0.5, 0) * 0.9
        grad = np.broadcast_to(col, (h, w, 3))
        img = Image.fromarray(np.dstack([grad.clip(0, 255), np.full((h, w), 255)]).astype(np.uint8), 'RGBA')
        m = Image.new('L', (w, h), 0)
        ImageDraw.Draw(m).rounded_rectangle((0, 0, w - 1, h - 1), rad, fill=255)
        self.img.paste(img, (x0, y0), m)
        self.d.rounded_rectangle((x0, y0, x1, y1), rad, outline=(0, 0, 0, 230), width=S)
        self.d.rounded_rectangle((x0 + S, y0 + S, x1 - S, y1 - S), max(rad - S, 1), outline=(255, 255, 255, 80), width=S)
        self.d.line((x0 + rad, y0 + h // 2, x1 - rad, y0 + h // 2), fill=(255, 255, 255, 30), width=S)
        if text:
            self.text(((box[0] + box[2]) / 2, (box[1] + box[3]) / 2), text, (f or F_SEMI)(size), (255, 255, 255), anchor='mm', shadow=True)

    def orb(self, cx, cy, r, colour=(40, 120, 230), glyph=None):
        """Vista's orb: a glass sphere, a dark rim, the highlight above, a
        glow from below."""
        cx, cy, r = cx * S, cy * S, r * S
        size = 2 * r
        yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
        dx, dy = (xx - r) / r, (yy - r) / r
        d2 = dx * dx + dy * dy
        inside = d2 <= 1
        c = np.array(mute(colour, 0.5), np.float32)
        shade = (0.55 + 0.45 * (dy + 1) / 2)[..., None] * c[None, None, :]
        low = np.clip((dy - 0.2) / 0.8, 0, 1) ** 2
        shade += (low * 120)[..., None] * np.array([0.6, 0.9, 1.0])
        hl = np.clip(1 - ((dx / 0.75) ** 2 + ((dy + 0.48) / 0.42) ** 2), 0, 1) ** 0.6
        shade = shade * (1 - hl[..., None] * 0.7) + 255 * hl[..., None] * 0.7
        a = np.where(inside, 255, 0).astype(np.uint8)
        rgba = np.dstack([shade.clip(0, 255).astype(np.uint8), a])
        ball = Image.fromarray(rgba, 'RGBA')
        glow = Image.new('RGBA', (size + 40 * S, size + 40 * S), (0, 0, 0, 0))
        ImageDraw.Draw(glow).ellipse((20 * S, 20 * S, 20 * S + size, 20 * S + size), fill=BLUE + (150,))
        glow = glow.filter(ImageFilter.GaussianBlur(9 * S))
        self.img.alpha_composite(glow, (int(cx - r - 20 * S), int(cy - r - 20 * S)))
        self.img.alpha_composite(ball, (int(cx - r), int(cy - r)))
        self.d = ImageDraw.Draw(self.img)
        self.d.ellipse((cx - r, cy - r, cx + r, cy + r), outline=(10, 25, 60, 255), width=S)
        if glyph is not None:
            self.img.alpha_composite(glyph, (int(cx - glyph.width / 2), int(cy - glyph.height / 2)))

    def text(self, xy, s, f, fill=(240, 242, 244), anchor='la', shadow=True):
        x, y = xy[0] * S, xy[1] * S
        if shadow:
            self.d.text((x + S, y + 2 * S), s, font=f, fill=(0, 0, 0, 150), anchor=anchor)
        self.d.text((x, y), s, font=f, fill=fill, anchor=anchor)

    def paste(self, im, x, y, reflect=0.0):
        self.img.alpha_composite(im, (int(x * S), int(y * S)))
        if reflect:
            r = im.transpose(Image.FLIP_TOP_BOTTOM)
            a = np.asarray(r).astype(np.float32)
            a[..., 3] *= np.linspace(reflect, 0, a.shape[0])[:, None] ** 1.2
            self.img.alpha_composite(Image.fromarray(a.astype(np.uint8), 'RGBA'), (int(x * S), int(y * S) + im.height + 2 * S))
        self.d = ImageDraw.Draw(self.img)

    def badge(self, x, y, n):
        """SPB's red count badge, as a glossy pill."""
        s = str(n)
        w = 14 + 8 * len(s)
        self.gel((x - w / 2, y - 11, x + w / 2, y + 11), colour=(210, 30, 30), text=s, size=13)

    def done(self):
        out = self.img.convert('RGB').resize((W, H), Image.LANCZOS)
        a = np.asarray(out).copy()
        a[..., 0] &= 0xF8; a[..., 1] &= 0xFC; a[..., 2] &= 0xF8  # RGB565
        return Image.fromarray(a)


def flip_clock(p, x, y, hh, mm, tile_w=78, tile_h=96):
    """The flip clock in glass tiles: each digit on two leaves split by the
    hinge, the upper leaf lighter, a reflection under the row."""
    digits = list(hh) + [':'] + list(mm)
    cx = x
    f = F_SEMI(70)
    row_top = y
    for ch in digits:
        if ch == ':':
            for dy in (32, 62):
                p.d.ellipse(p.r(cx + 6, y + dy - 6, cx + 18, y + dy + 6), fill=(230, 236, 244, 255))
            cx += 26
            continue
        box = (cx, y, cx + tile_w, y + tile_h)
        x0, y0, x1, y1 = p.r(*box)
        tile = Image.new('RGBA', (x1 - x0, y1 - y0))
        td = ImageDraw.Draw(tile)
        for yy in range(y1 - y0):
            t = yy / (y1 - y0)
            v = 62 - 40 * t if t < 0.5 else 30 - 18 * (t - 0.5)
            td.line((0, yy, x1 - x0, yy), fill=(int(v * 0.7), int(v * 0.72), int(v * 0.78), 250))
        m = Image.new('L', tile.size, 0)
        ImageDraw.Draw(m).rounded_rectangle((0, 0, tile.width - 1, tile.height - 1), 9 * S, fill=255)
        p.img.paste(tile, (x0, y0), m)
        p.d = ImageDraw.Draw(p.img)
        p.text((cx + tile_w / 2, y + tile_h / 2 + 2), ch, f, (238, 244, 252), anchor='mm', shadow=False)
        # The hinge: a dark split and a light line under it.
        mid = y0 + (y1 - y0) // 2
        p.d.line((x0, mid, x1, mid), fill=(0, 0, 0, 230), width=2 * S)
        p.d.line((x0, mid + 2 * S, x1, mid + 2 * S), fill=(255, 255, 255, 40), width=S)
        p.d.rounded_rectangle((x0, y0, x1, y1), 9 * S, outline=(150, 190, 240, 140), width=S)
        p.d.rectangle((x0 + 3 * S, y0 + 2 * S, x1 - 3 * S, y0 + (mid - y0) // 2), fill=(255, 255, 255, 26))
        cx += tile_w + 8
    # The row's reflection.
    x0, y0, x1, y1 = p.r(x, row_top, cx, row_top + tile_h)
    strip = p.img.crop((x0, y0, x1, y1)).transpose(Image.FLIP_TOP_BOTTOM)
    a = np.asarray(strip).astype(np.float32)
    a[..., 3] *= (np.linspace(0.35, 0, a.shape[0]) ** 1.3)[:, None]
    p.img.alpha_composite(Image.fromarray(a.astype(np.uint8), 'RGBA'), (x0, y1 + 3 * S))
    p.d = ImageDraw.Draw(p.img)
    return cx


def status_tile(p, x, y, w, label, value, draw_glyph, on=True):
    p.glass((x, y, x + w, y + 82), radius=12, alpha=120)
    draw_glyph(p, x + w / 2, y + 30, on)
    p.text((x + w / 2, y + 66), value, F_SEMI(15), anchor='mm')


def g_battery(p, cx, cy, on, level=0.82):
    x0, y0, x1, y1 = cx - 13, cy - 20, cx + 13, cy + 20
    p.d.rounded_rectangle(p.r(x0, y0, x1, y1), 4 * S, fill=(30, 34, 40, 255), outline=(200, 210, 220, 255), width=S)
    p.d.rectangle(p.r(cx - 5, y0 - 4, cx + 5, y0), fill=(200, 210, 220, 255))
    top = y1 - 3 - (y1 - y0 - 6) * level
    p.gel((x0 + 3, top, x1 - 3, y1 - 3), colour=(60, 190, 70), radius=2)


def g_wifi(p, cx, cy, on):
    col = (120, 200, 255, 255) if on else (120, 120, 130, 255)
    for k, r in enumerate((24, 16, 8)):
        p.d.arc(p.r(cx - r, cy - r + 8, cx + r, cy + r + 8), 220, 320, fill=col, width=4 * S)
    p.d.ellipse(p.r(cx - 4, cy + 6, cx + 4, cy + 14), fill=col)


def g_bt(p, cx, cy, on):
    col = (120, 200, 255, 255) if on else (150, 155, 165, 255)
    pts = [(cx - 8, cy - 10), (cx + 8, cy + 6), (cx, cy + 16), (cx, cy - 16), (cx + 8, cy - 6), (cx - 8, cy + 10)]
    p.d.line([tuple(v * S for v in q) for q in pts], fill=col, width=3 * S, joint='curve')


def g_speaker(p, cx, cy, on):
    p.d.polygon([tuple(v * S for v in q) for q in [(cx - 14, cy - 6), (cx - 6, cy - 6), (cx + 4, cy - 15), (cx + 4, cy + 15), (cx - 6, cy + 6), (cx - 14, cy + 6)]],
                fill=(225, 232, 240, 255))
    for r in (9, 16):
        p.d.arc(p.r(cx + 2 - r, cy - r, cx + 2 + r, cy + r), 300, 60, fill=(120, 200, 255, 255), width=3 * S)


# ---- the pages ------------------------------------------------------------

def today():
    p = Page()
    p.text((240, 22), 'Thursday, December 4', F_SEMI(17), anchor='mm')
    end = flip_clock(p, 70, 36, '9', '41', tile_w=84, tile_h=104)
    p.text((end + 4, 128), 'AM', F_SEMI(20), anchor='ls')
    p.text((240, 168), 'Alarm 6:30 AM   ·   Dentist at 10:30 AM', F_UI(15), (215, 225, 238), anchor='mm')
    # Weather: the hero glyph standing out of its glass, four days under it.
    p.glass((14, 186, 466, 330), alpha=110, glow=(60, 120, 200))
    p.paste(weather_pic(3, 150), 20, 176)
    p.text((178, 236), '68°', F_LIGHT(62), anchor='ls')
    p.text((180, 260), 'Partly cloudy · Seattle', F_UI(15), (215, 225, 238))
    p.text((180, 282), 'High 75°  Low 52°', F_UI(15), (215, 225, 238))
    for k, (day, n, t) in enumerate([('FRI', 1, '73°'), ('SAT', 3, '63°'), ('SUN', 12, '61°'), ('MON', 4, '59°')]):
        x = 336 + (k % 2) * 64
        y = 200 + (k // 2) * 62
        p.paste(weather_pic(n, 44), x + 6, y + 2)
        p.text((x + 28, y + 46), f'{day} {t}', F_SEMI(11), anchor='mm')
    # Status as 3D objects with their values; tap to toggle.
    tw = (452 - 3 * 8) / 4
    for k, (lab, val, g, on) in enumerate([('Battery', '82%', g_battery, True), ('Wi-Fi', 'Home', g_wifi, True),
                                           ('Bluetooth', 'Off', g_bt, False), ('Sound', '40%', g_speaker, True)]):
        status_tile(p, 14 + k * (tw + 8), 344, tw, lab, val, g, on)
    # Live tiles: counts from our own stores, the red badge when new.
    for k, (ic, lab, n) in enumerate([('Inbox', 'Mail', 3), ('Calendar', 'Today', 2), ('Tasks', 'Due', 2), ('Notes', 'Notes', 0)]):
        x = 14 + k * (tw + 8)
        p.glass((x, 438, x + tw, 550), radius=12, alpha=110)
        p.paste(icon(ic, 48), x + tw / 2 - 24, 450, reflect=0.0)
        p.text((x + tw / 2, 530), lab, F_SEMI(14), anchor='mm')
        if n:
            p.badge(x + tw - 18, 450, n)
    return p.done()


def games():
    p = Page(dim=0.45, tint=(70, 30, 110))
    # SPB's Games backdrop: purple diagonal light stripes over the glass.
    over = Image.new('RGBA', p.img.size, (0, 0, 0, 0))
    od = ImageDraw.Draw(over)
    for k in range(-6, 12):
        x = k * 90 * S
        od.polygon([(x, 0), (x + 40 * S, 0), (x - 260 * S, H * S), (x - 300 * S, H * S)], fill=(200, 190, 230, 12))
    p.img.alpha_composite(over)
    p.d = ImageDraw.Draw(p.img)
    p.text((22, 16), 'CONTINUE', F_SEMI(13), (210, 200, 235))
    p.glass((14, 38, 466, 236), alpha=120, glow=(140, 90, 220))
    gi = icon('Games', 64).resize((120 * S, 120 * S), Image.LANCZOS)
    p.paste(gi, 34, 56, reflect=0.4)
    p.text((178, 92), 'Half-Life', F_LIGHT(40), anchor='ls')
    p.text((180, 118), 'Played today, 25 min in all', F_UI(15), (215, 210, 235))
    p.text((180, 140), '27.1 fps last time · 509 MB', F_UI(15), (215, 210, 235))
    p.gel((180, 168, 330, 214), colour=(60, 160, 60), text='Play', size=20)
    p.text((22, 258), 'GAMES  ·  2', F_SEMI(13), (210, 200, 235))
    p.glass((14, 280, 466, 550), alpha=110)
    for k, (ic, name) in enumerate([('Games', 'Half-Life'), ('Folder', 'Add a game')]):
        x = 30 + k * 146
        if k == 0:
            p.d.rounded_rectangle(p.r(x - 6, 296, x + 126, 440), 14 * S, outline=BLUE + (255,), width=3 * S)
        p.paste(icon(ic, 64).resize((96 * S, 96 * S), Image.LANCZOS), x + 14, 304, reflect=0.3)
        p.text((x + 60, 430), name, F_SEMI(15), anchor='mm')
    p.text((240, 520), 'Games in Ports on the card show up here by themselves', F_UI(13), (200, 195, 220), anchor='mm')
    return p.done()


def applications():
    p = Page(dim=0.45)
    p.text((22, 14), 'FAVORITES', F_SEMI(13), (205, 215, 230))
    p.glass((14, 36, 466, 168), alpha=110, glow=(60, 140, 220))
    for k, (ic, name) in enumerate([('Inbox', 'Mail'), ('Calendar', 'Calendar'), ('Contacts', 'Contacts'), ('Weather', 'Weather')]):
        x = 26 + k * 110
        p.paste(icon(ic, 64), x + 18, 46, reflect=0.35)
        p.text((x + 50, 150), name, F_SEMI(14), anchor='mm')
    p.text((22, 184), 'RECENTLY USED', F_SEMI(13), (205, 215, 230))
    p.glass((14, 206, 466, 300), alpha=110)
    for k, (ic, name) in enumerate([('Notes', 'Notes'), ('Calculator', 'Calculator'), ('Games', 'Half-Life'), ('Tasks', 'Tasks')]):
        x = 26 + k * 110
        p.paste(icon(ic, 48), x + 26, 216)
        p.text((x + 50, 284), name, F_UI(13), anchor='mm')
    p.text((22, 316), 'ALL PROGRAMS', F_SEMI(13), (205, 215, 230))
    p.glass((14, 338, 466, 550), alpha=110)
    allp = ['Calendar', 'Contacts', 'Tasks', 'Notes', 'Weather', 'Calculator', 'Pictures & Videos', 'Clock & Alarms',
            'Media', 'File Explorer', 'Settings', 'Search']
    for k, ic in enumerate(allp):
        x = 24 + (k % 6) * 74
        y = 350 + (k // 6) * 98
        if k == 0:
            p.d.rounded_rectangle(p.r(x - 2, y - 4, x + 70, y + 88), 12 * S, outline=BLUE + (255,), width=3 * S)
        p.paste(icon(ic, 48), x + 10, y + 4)
        p.text((x + 34, y + 72), ic.split(' ')[0], F_UI(12), anchor='mm')
    return p.done()


def cover(c1, c2, size=200):
    """A stand-in album cover: a two-colour gradient with a soft disc."""
    im = Image.new('RGBA', (size * S, size * S))
    a = np.zeros((size * S, size * S, 4), np.float32)
    t = np.linspace(0, 1, size * S)
    for ch in range(3):
        a[..., ch] = c1[ch] + (c2[ch] - c1[ch]) * (t[None, :] * 0.5 + t[:, None] * 0.5)
    a[..., 3] = 255
    im = Image.fromarray(a.astype(np.uint8), 'RGBA')
    d = ImageDraw.Draw(im)
    r = size * S
    d.ellipse((r * 0.2, r * 0.2, r * 0.8, r * 0.8), outline=(255, 255, 255, 90), width=3 * S)
    d.ellipse((r * 0.45, r * 0.45, r * 0.55, r * 0.55), fill=(255, 255, 255, 120))
    return im


PHOTOS = sorted((root / 'local/wallpapers/c6').glob('*.jpg'))


def photo(k, w, h):
    """A stand-in photo (the local wallpaper set; never committed)."""
    im = Image.open(PHOTOS[k % len(PHOTOS)]).convert('RGB')
    k2 = max(w * S / im.width, h * S / im.height)
    im = im.resize((int(im.width * k2) + 1, int(im.height * k2) + 1), Image.LANCZOS)
    x, y = (im.width - w * S) // 2, (im.height - h * S) // 2
    return im.crop((x, y, x + w * S, y + h * S)).convert('RGBA')


def warp(im, quad_px):
    """A picture on a perspective quad (the 3D core's `Paint::Projected`)."""
    w, h = im.size
    tl, tr, br, bl = [(x * S, y * S) for x, y in quad_px]
    A, B = [], []
    for (x, y), (u, v) in zip([tl, tr, br, bl], [(0, 0), (w, 0), (w, h), (0, h)]):
        A.append([x, y, 1, 0, 0, 0, -u * x, -u * y]); B.append(u)
        A.append([0, 0, 0, x, y, 1, -v * x, -v * y]); B.append(v)
    c = np.linalg.solve(np.array(A, float), np.array(B, float))
    return im.transform((W * S, H * S), Image.PERSPECTIVE, c.tolist(), Image.BICUBIC)


def flow(p, items, cy, front_w, side_w, gap, tilt, reflect=0.4):
    """Cover flow: the middle picture face on, the others turned, each with
    its mirror under it (the 3D core's quads, as the ring's)."""
    n = len(items)
    mid = n // 2
    order = sorted(range(n), key=lambda k: -abs(k - mid))
    for k in order:
        im = items[k]
        off = k - mid
        if off == 0:
            x0, x1 = 240 - front_w / 2, 240 + front_w / 2
            h = front_w * im.height / im.width
            q = [(x0, cy - h / 2), (x1, cy - h / 2), (x1, cy + h / 2), (x0, cy + h / 2)]
        else:
            sgn = 1 if off > 0 else -1
            xa = 240 + sgn * (front_w / 2 + gap + (abs(off) - 1) * side_w * 0.55)
            xb = xa + sgn * side_w * 0.5
            h = front_w * im.height / im.width
            near, far = h / 2, h / 2 * tilt
            q = ([(xa, cy - near), (xb, cy - far), (xb, cy + far), (xa, cy + near)] if sgn > 0
                 else [(xb, cy - far), (xa, cy - near), (xa, cy + near), (xb, cy + far)])
        p.img.alpha_composite(warp(im, q))
        # The mirror.
        r = im.transpose(Image.FLIP_TOP_BOTTOM)
        a = np.asarray(r).astype(np.float32)
        a[..., 3] *= (np.linspace(reflect, 0, a.shape[0]) ** 1.3)[:, None]
        r = Image.fromarray(a.astype(np.uint8), 'RGBA')
        qb = [(q[3][0], q[3][1] + 3), (q[2][0], q[2][1] + 3),
              (q[2][0], q[2][1] + 3 + (q[2][1] - q[1][1])), (q[3][0], q[3][1] + 3 + (q[3][1] - q[0][1]))]
        p.img.alpha_composite(warp(r, qb))
    p.d = ImageDraw.Draw(p.img)


def music():
    p = Page(dim=0.6)
    covers = [photo(k, 200, 200) for k in (2, 5, 8, 11, 13)]
    flow(p, covers, 150, 210, 170, 26, 0.72)
    p.text((240, 300), 'Blue Monday', F_LIGHT(34), anchor='mm')
    p.text((240, 330), 'New Order  ·  Substance', F_UI(16), (210, 220, 235), anchor='mm')
    p.glass((14, 352, 466, 550), alpha=130, glow=(60, 150, 140))
    # The progress: a glowing glass track.
    p.d.rounded_rectangle(p.r(34, 376, 446, 386), 5 * S, fill=(10, 14, 20, 255), outline=(255, 255, 255, 50), width=S)
    p.gel((34, 376, 34 + 412 * 0.36, 386), colour=(70, 200, 190), radius=5)
    p.text((34, 404), '2:41', F_UI(13), (200, 210, 225))
    p.text((446, 404), '7:29', F_UI(13), (200, 210, 225), anchor='ra')
    # Transport: gel keys and the play orb in the middle.
    tri = Image.new('RGBA', (40 * S, 40 * S), (0, 0, 0, 0))
    ImageDraw.Draw(tri).polygon([(10 * S, 6 * S), (10 * S, 34 * S), (34 * S, 20 * S)], fill=(255, 255, 255, 255))
    p.gel((64, 440, 154, 490), colour=(50, 60, 80), text='⏮', size=22, f=F_SYM)
    p.gel((326, 440, 416, 490), colour=(50, 60, 80), text='⏭', size=22, f=F_SYM)
    pause = Image.new('RGBA', (40 * S, 40 * S), (0, 0, 0, 0))
    pd = ImageDraw.Draw(pause)
    pd.rectangle((10 * S, 8 * S, 17 * S, 32 * S), fill=(255, 255, 255, 255))
    pd.rectangle((23 * S, 8 * S, 30 * S, 32 * S), fill=(255, 255, 255, 255))
    p.orb(240, 465, 40, colour=(30, 140, 130), glyph=pause)
    p.text((240, 530), 'Up next: Bizarre Love Triangle', F_UI(14), (200, 215, 225), anchor='mm')
    return p.done()


def videos():
    p = Page(dim=0.6)
    shots = [photo(k, 200, 112) for k in (0, 3, 6, 9, 12)]
    flow(p, shots, 120, 300, 200, 22, 0.7)
    p.text((240, 228), 'Trip to the coast', F_LIGHT(30), anchor='mm')
    p.text((240, 256), '23:40  ·  stopped at 12:05', F_UI(15), (210, 220, 235), anchor='mm')
    p.gel((150, 276, 330, 322), colour=(200, 90, 70), text='Continue', size=18)
    p.text((22, 346), 'ON THE CARD', F_SEMI(13), (205, 215, 230))
    p.glass((14, 368, 466, 550), alpha=120, glow=(200, 100, 90))
    for k, (name, ln) in enumerate([('Birthday', '4:12'), ('Snow day', '1:58'), ('Concert', '9:31')]):
        x = 26 + k * 148
        th = photo(4 + k * 3, 136, 78)
        p.paste(th, x, 382, reflect=0.25)
        p.text((x + 130, 452), ln, F_SEMI(12), anchor='ra')
        p.text((x, 500), name, F_SEMI(15))
    return p.done()


def pictures():
    p = Page(dim=0.6)
    # SPB's photo stack, fanned in perspective, with its mirror.
    photos = [photo(k, 220, 220) for k in (7, 10, 1)]
    for k, (ph, ang) in enumerate(zip(photos, (-11, 7, -2))):
        fr = Image.new('RGBA', (ph.width + 16 * S, ph.height + 16 * S), (245, 245, 240, 255))
        fr.paste(ph, (8 * S, 8 * S))
        fr = fr.rotate(ang, expand=True, resample=Image.BICUBIC)
        sh = Image.new('RGBA', fr.size, (0, 0, 0, 0))
        sh.putalpha(fr.split()[3].point(lambda v: v * 0.5))
        sh = sh.filter(ImageFilter.GaussianBlur(6 * S))
        x, y = 240 * S - fr.width // 2 + k * 6 * S, 30 * S
        p.img.alpha_composite(sh, (x + 6 * S, y + 10 * S))
        p.img.alpha_composite(fr, (x, y))
    top = p.img.crop((0, 30 * S, W * S, 290 * S)).transpose(Image.FLIP_TOP_BOTTOM)
    a = np.asarray(top).astype(np.float32)
    a[..., 3] *= (np.linspace(0.28, 0, a.shape[0]) ** 1.5)[:, None]
    p.d = ImageDraw.Draw(p.img)
    p.text((240, 306), 'December 2026  ·  9 pictures', F_SEMI(16), anchor='mm')
    p.glass((14, 326, 466, 550), alpha=120, glow=(210, 170, 90))
    cols = [((120, 80, 40), (250, 200, 120)), ((40, 90, 140), (160, 220, 250)), ((140, 60, 90), (250, 160, 190)),
            ((40, 110, 60), (150, 220, 130)), ((90, 70, 140), (200, 170, 250)), ((140, 110, 40), (250, 220, 120)),
            ((40, 80, 100), (120, 200, 220)), ((110, 50, 50), (240, 140, 120))]
    for k, (c1, c2) in enumerate(cols):
        x = 26 + (k % 4) * 108
        y = 338 + (k // 4) * 104
        th = photo(k + 2, 96, 96)
        p.paste(th, x, y)
        if k == 0:
            p.d.rounded_rectangle(p.r(x - 3, y - 3, x + 99, y + 99), 6 * S, outline=BLUE + (255,), width=3 * S)
    return p.done()


def analog(p, cx, cy, r, h, m):
    """A glass analog clock in a chrome ring (SPB's Clockworks, ours)."""
    R = r * S
    size = 2 * R
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    dx, dy = (xx - R) / R, (yy - R) / R
    d = np.sqrt(dx * dx + dy * dy)
    face = np.zeros((size, size, 4), np.float32)
    ring = (d > 0.88) & (d <= 1)
    ang = np.arctan2(dy, dx)
    chrome = 150 + 100 * np.cos(ang * 2 + 0.8)
    face[ring, 0] = chrome[ring]; face[ring, 1] = chrome[ring]; face[ring, 2] = chrome[ring] + 10
    inner = d <= 0.88
    face[inner, 0] = 18 + 20 * (1 - d[inner]); face[inner, 1] = 24 + 26 * (1 - d[inner]); face[inner, 2] = 40 + 50 * (1 - d[inner])
    face[..., 3] = np.where(d <= 1, 255, 0)
    hl = np.clip(1 - ((dx / 0.7) ** 2 + ((dy + 0.45) / 0.38) ** 2), 0, 1) ** 0.8 * inner
    for ch in range(3):
        face[..., ch] = face[..., ch] * (1 - hl * 0.45) + 255 * hl * 0.45
    im = Image.fromarray(face.clip(0, 255).astype(np.uint8), 'RGBA')
    d2 = ImageDraw.Draw(im)
    for k in range(12):
        a = k * math.pi / 6
        r0, r1 = (0.68, 0.82) if k % 3 else (0.62, 0.82)
        d2.line((R + R * r0 * math.cos(a), R + R * r0 * math.sin(a), R + R * r1 * math.cos(a), R + R * r1 * math.sin(a)),
                fill=(230, 236, 244, 255), width=(3 if k % 3 else 5) * S)
    for frac, ln, wd, col in ((((h % 12) + m / 60) / 12, 0.45, 7, (240, 244, 250)), (m / 60, 0.7, 4, (240, 244, 250))):
        a = frac * 2 * math.pi - math.pi / 2
        d2.line((R, R, R + R * ln * math.cos(a), R + R * ln * math.sin(a)), fill=col + (255,), width=wd * S)
    d2.ellipse((R - 7 * S, R - 7 * S, R + 7 * S, R + 7 * S), fill=BLUE + (255,))
    p.paste(im, cx - r, cy - r)


def agenda():
    p = Page(tint=(150, 110, 30), dim=0.45)   # Professional's gold mood, ours
    analog(p, 112, 108, 94, 9, 41)
    p.text((224, 40), 'Thursday', F_SEMI(18), (225, 220, 210))
    p.text((224, 122), '9:41', F_LIGHT(58), anchor='ls')
    p.text((340, 122), 'AM', F_SEMI(18), anchor='ls')
    p.text((224, 150), 'December 4, 2026', F_UI(16), (220, 215, 205))
    p.text((224, 176), 'Alarm 6:30 AM tomorrow', F_UI(15), (220, 215, 205))
    p.glass((14, 216, 466, 396), alpha=140, tint=(24, 22, 20), glow=(220, 170, 60))
    p.text((30, 242), 'TODAY', F_SEMI(13), (215, 205, 185))
    for k, (t, what, c) in enumerate([('10:30 AM', 'Dentist', (217, 144, 126)), ('1:00 PM', 'Lunch with Sam', (116, 177, 167)),
                                      ('6:15 PM', 'Soccer practice', (116, 157, 211))]):
        y = 262 + k * 44
        p.gel((30, y, 36, y + 34), colour=c, radius=3)
        p.text((48, y + 22), t, F_SEMI(15), (240, 230, 210), anchor='ls')
        p.text((150, y + 22), what, F_UI(17), anchor='ls')
    p.glass((14, 408, 466, 550), alpha=140, tint=(24, 22, 20))
    p.text((30, 434), 'TASKS DUE', F_SEMI(13), (215, 205, 185))
    for k, (what, done) in enumerate([('Renew library books', False), ('Call the garage', True)]):
        y = 452 + k * 44
        if done:
            p.gel((30, y, 60, y + 30), colour=(60, 170, 70), radius=6, text='✓', size=16, f=F_SYM)
        else:
            p.d.rounded_rectangle(p.r(30, y, 60, y + 30), 6 * S, outline=(230, 220, 200, 255), width=2 * S)
        p.text((74, y + 22), what, F_UI(17), (180, 175, 160) if done else (245, 240, 230), anchor='ls')
    return p.done()


def gauge(p, cx, cy, r, frac, colour, label, value):
    """A ring gauge: a dark glass track, the value's arc glowing."""
    box = p.r(cx - r, cy - r, cx + r, cy + r)
    p.d.ellipse(box, outline=(10, 14, 20, 255), width=14 * S)
    glow = Image.new('RGBA', p.img.size, (0, 0, 0, 0))
    ImageDraw.Draw(glow).arc(box, -90, -90 + 360 * frac, fill=mute(colour, 0.55) + (255,), width=14 * S)
    p.img.alpha_composite(glow.filter(ImageFilter.GaussianBlur(5 * S)))
    p.img.alpha_composite(glow)
    p.d = ImageDraw.Draw(p.img)
    p.d.arc(box, -90, -90 + 360 * frac, fill=(255, 255, 255, 90), width=3 * S)
    p.text((cx, cy - 4), value, F_LIGHT(30), anchor='mm')
    p.text((cx, cy + 24), label, F_SEMI(11), (200, 210, 225), anchor='mm')


def system():
    p = Page(dim=0.55)
    p.glass((14, 10, 466, 186), alpha=120, glow=(60, 170, 90))
    gauge(p, 90, 96, 62, 0.82, (70, 210, 90), 'BATTERY', '82%')
    gauge(p, 240, 96, 62, 0.62, (230, 190, 80), 'CARD FREE', '1.2 GB')
    gauge(p, 390, 96, 62, 0.31, (90, 170, 255), 'MEMORY', '31%')
    # Toggles as glass orbs, lit when on (SPB's status you tap).
    wifi = Image.new('RGBA', (60 * S, 60 * S), (0, 0, 0, 0))
    for k, (name, on, col) in enumerate([('Wi-Fi', True, (40, 120, 230)), ('Bluetooth', False, (70, 75, 90)),
                                          ('Sound', True, (40, 120, 230)), ('Rotate', False, (70, 75, 90))]):
        cx = 72 + k * 112
        p.orb(cx, 238, 34, colour=col)
        glyph = {0: g_wifi, 1: g_bt, 2: g_speaker, 3: g_bt}[k]
        if k != 3:
            glyph(p, cx, 236 if k else 228, on)
        else:
            p.d.arc(p.r(cx - 16, 222, cx + 16, 254), 30, 330, fill=(200, 205, 215, 255), width=3 * S)
        p.text((cx, 292), name, F_SEMI(14), anchor='mm')
    p.glass((14, 314, 466, 418), alpha=120)
    for k, (lab, v) in enumerate([('Brightness', 0.7), ('Volume', 0.4)]):
        y = 340 + k * 44
        p.text((30, y), lab, F_SEMI(14), anchor='lm')
        p.d.rounded_rectangle(p.r(140, y - 7, 446, y + 7), 7 * S, fill=(8, 12, 18, 255), outline=(255, 255, 255, 50), width=S)
        p.gel((140, y - 7, 140 + 306 * v, y + 7), colour=(40, 140, 240), radius=7)
        p.orb(140 + 306 * v, y, 13, colour=(200, 210, 225))
    # The task manager (SPB's), and the desktop switch.
    p.glass((14, 430, 466, 550), alpha=120)
    p.text((30, 452), 'RUNNING', F_SEMI(13), (205, 215, 230))
    for k, (ic, name) in enumerate([('Weather', 'Weather'), ('Notes', 'Notes')]):
        x = 30 + k * 150
        p.paste(icon(ic, 32), x, 466)
        p.text((x + 40, 482), name, F_UI(15), anchor='lm')
        p.d.ellipse(p.r(x + 112, 472, x + 132, 492), fill=(180, 40, 40, 255))
        p.text((x + 122, 482), '×', F_SEMI(14), anchor='mm', shadow=False)
    p.gel((330, 458, 450, 504), colour=(40, 120, 230), text='Modern', size=15)
    p.text((390, 526), 'Classic: tap to switch', F_UI(12), (200, 210, 225), anchor='mm')
    return p.done()


PAGES = [
    ('today', 'Today', (122, 173, 211), today),
    ('games', 'Games', (167, 142, 212), games),
    ('applications', 'Applications', (127, 208, 255), applications),
    ('music', 'Music', (116, 177, 167), music),
    ('videos', 'Videos', (217, 144, 134), videos),
    ('pictures', 'Pictures', (210, 179, 123), pictures),
    ('agenda', 'Agenda', (220, 170, 60), agenda),
    ('system', 'System', (129, 192, 139), system),
]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for key, _, _, fn in PAGES:
        fn().save(OUT / f'{key}.png')
        print(key)


if __name__ == '__main__':
    main()
