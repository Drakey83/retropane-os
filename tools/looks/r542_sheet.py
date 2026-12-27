"""R542: the light look through candidate highlight maps (the contrast
dial's mechanism, a 256-entry map a channel), the dark look beside.
Measures each light screen's mean relative luminance (% of white) and the
contrast of black-ish words on its brightest common field.

usage: r542_sheet.py <preview dir> <out.png> <screen> [<screen> ...]
"""
import sys
import numpy as np
from PIL import Image, ImageDraw, ImageFont

src, out, screens = sys.argv[1], sys.argv[2], sys.argv[3:]


def lin(v):
    v = v / 255.0
    return np.where(v <= 0.04045, v / 12.92, ((v + 0.055) / 1.055) ** 2.4)


def lum(img):
    a = lin(np.asarray(img, dtype=np.float64)[..., :3])
    return a[..., 0] * 0.2126 + a[..., 1] * 0.7152 + a[..., 2] * 0.0722


def knee(top, start=150, warm=0.0):
    """Values under `start` kept; over it bent smoothly so 255 lands on
    `top` (a quadratic ease, monotonic, no step). `warm`: the blue channel's
    highlights a further share lower (a warmer white)."""
    maps = []
    assert top - start >= (255 - start) / 2, "not monotonic"
    for ch in range(3):
        t = top * (1 - warm) if ch == 2 else top
        m = []
        for v in range(256):
            if v <= start:
                m.append(v)
                continue
            x = (v - start) / (255 - start)  # 0..1
            # slope 1 where it starts, 255 lands on t; monotonic while
            # t - start >= (255 - start) / 2
            full = 255 - start
            y = start + full * x - (full - (t - start)) * x * x
            m.append(int(round(min(255, max(0, y)))))
        maps.append(np.array(m, dtype=np.uint8))
    return maps


VARIANTS = [
    ("A  now (R234's band)", None),
    ("B  highlights to 88%", knee(225)),
    ("C  highlights to 78%", knee(200, start=130)),
    ("D  B, warmer white", knee(225, warm=0.06)),
]


def apply(img, maps):
    if maps is None:
        return img
    a = np.asarray(img.convert("RGB"))
    o = np.stack([maps[c][a[..., c]] for c in range(3)], axis=-1)
    return Image.fromarray(o, "RGB")


def stats(img):
    L = lum(img)
    mean = L.mean() * 100
    top2 = np.percentile(L, 98) * 100
    # black-ish words on the brightest common field (the 90th percentile)
    field = np.percentile(L, 90)
    ink = np.percentile(L, 1)
    cr = (field + 0.05) / (ink + 0.05)
    return mean, top2, cr


W = 240  # each screen drawn at half size
H = 320
cols = len(VARIANTS) + 1
pad = 10
head = 40
label_h = 34
rows = len(screens)
sheet = Image.new("RGB", (pad + cols * (W + pad), head + rows * (H + label_h + pad)), (24, 26, 30))
d = ImageDraw.Draw(sheet)
try:
    f = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 15)
    fs = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 12)
except OSError:
    f = fs = ImageFont.load_default()
for k, (name, _) in enumerate(VARIANTS):
    d.text((pad + k * (W + pad), 10), name, fill=(235, 235, 235), font=f)
d.text((pad + len(VARIANTS) * (W + pad), 10), "the dark look (unchanged)", fill=(235, 235, 235), font=f)
report = []
for r, s in enumerate(screens):
    light = Image.open(f"{src}/{s}.png").convert("RGB")
    dark = Image.open(f"{src}/{s}-dark.png").convert("RGB")
    y = head + r * (H + label_h + pad)
    for k, (name, maps) in enumerate(VARIANTS):
        v = apply(light, maps)
        mean, top2, cr = stats(v)
        report.append((s, name.split()[0], mean, top2, cr))
        x = pad + k * (W + pad)
        sheet.paste(v.resize((W, H), Image.LANCZOS), (x, y))
        d.text((x, y + H + 4), f"{mean:.0f}% of white, brightest {top2:.0f}%, words {cr:.1f}:1", fill=(200, 200, 200), font=fs)
    x = pad + len(VARIANTS) * (W + pad)
    sheet.paste(dark.resize((W, H), Image.LANCZOS), (x, y))
    d.text((x, y + H + 4), s, fill=(160, 160, 160), font=fs)
sheet.save(out)
for row in report:
    print("%-34s %s  mean %5.1f%%  top2 %5.1f%%  words %4.1f:1" % row)
