"""LegacySync's icon, the question sheet (R940, kit 22): the three drawings of
icon_drafts_9c_legacysync.js at the X51v's real size on real renders of the
pages that show icons (Applications, Classic's desktop and its Start), both
looks. The new icon is laid over the pages; the program it stands in for on
a full page is taken off first.

    python tools/mockups/legacysync_icon_sheet.py <renders folder> <DidactGothic.ttf> <out.png>

The renders are `cargo xtask ui-preview`'s: ring-3-applications,
music-w1-classic-large (both with -dark) and classic-start-s3-vista.
"""
import base64, io, pathlib, subprocess, sys, tempfile
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

here = pathlib.Path(__file__).resolve().parent
src, ttf, out = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
CHROME = r'C:\Program Files\Google\Chrome\Application\chrome.exe'
font = lambda n: ImageFont.truetype(ttf, n)
load = lambda n: Image.open(src / f'{n}.png').convert('RGB')


def drawings():
    """The three at 512 px, from the vector sources."""
    b = io.BytesIO()
    load('01-today').resize((468, 644), Image.LANCZOS).save(b, 'PNG')
    js = f'var X51V_SCREEN="data:image/png;base64,{base64.b64encode(b.getvalue()).decode()}";' + '\n'.join(
        f.read_text(encoding='utf-8') for f in [here / 'icon_drafts.js'] + sorted(here.glob('icon_drafts_*.js')))
    page = ('<!doctype html><meta charset=utf-8><style>html,body{margin:0;background:transparent}'
            'svg{position:absolute;width:512px;height:512px}</style><body><script>' + js +
            ';"ABC".split("").forEach((n,i)=>document.body.insertAdjacentHTML("beforeend",`<svg viewBox="0 0 256 256" '
            'style="left:${i*512}px;top:0">${ICONS["LegacySync "+n]}</svg>`))</script></body>')
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        (d / 'i.html').write_text(page, encoding='utf-8')
        subprocess.run([CHROME, '--headless=new', '--disable-gpu', '--hide-scrollbars', '--default-background-color=00000000',
                        '--window-size=1536,512', f'--screenshot={d / "i.png"}', (d / 'i.html').as_uri()], check=True, capture_output=True)
        im = Image.open(d / 'i.png').convert('RGBA')
        return [im.crop((i * 512, 0, i * 512 + 512, 512)) for i in range(3)]


def clear(im, boxes):
    """What lies in `boxes` taken off the glass: filled in from their edges."""
    a = np.asarray(im).astype(np.float32).copy()
    for x0, y0, x1, y1 in boxes:
        r = a[y0 - 1:y1 + 1, x0 - 1:x1 + 1]
        r[1:-1, 1:-1] = (r[0].mean(0) + r[-1].mean(0)) / 2
        for _ in range(1500):
            r[1:-1, 1:-1] = (r[:-2, 1:-1] + r[2:, 1:-1] + r[1:-1, :-2] + r[1:-1, 2:]) / 4
    return Image.fromarray(a.clip(0, 255).astype(np.uint8))


def put(im, icon, x, y, side):
    i = icon.resize((side, side), Image.LANCZOS)
    im.paste(i, (x, y), i)


def label(im, cx, base, text, size, color, halo=None, spread=0):
    """`text` middled on `cx` (or from it, spread < 0), as the OS writes it."""
    f, d = font(size), ImageDraw.Draw(im)
    w = sum(d.textlength(c, f) + abs(spread) for c in text) - abs(spread)
    for pass_ in ([halo] if halo else []) + [color]:
        t = Image.new('RGBA', im.size)
        x = cx if spread < 0 else cx - w / 2
        for c in text:
            ImageDraw.Draw(t).text((x, base), c, fill=pass_, font=f, anchor='ls')
            x += d.textlength(c, f) + abs(spread)
        if halo and pass_ is halo:
            t = t.filter(ImageFilter.GaussianBlur(1.2))
            im.paste(t, (0, 0), t)
        im.paste(t, (0, 0), t)


def applications(icon, dark):
    im = clear(load('ring-3-applications' + dark), [(380, 444, 438, 496), (376, 494, 442, 516)])
    put(im, icon, 384, 446, 48)
    label(im, 408, 509, 'LegacySync', 14, '#f2f4f8' if dark else '#101418', spread=1.2)
    return im.crop((16, 352, 464, 530))


def desktop(icon, dark):
    im = load('music-w1-classic-large' + dark)
    put(im, icon, 36, 452, 48)
    label(im, 60, 524, 'LegacySync', 18, '#ffffff', halo='#000000')
    return im.crop((6, 256, 454, 536))


def start(icon):
    im = clear(load('classic-start-s3-vista'), [(19, 440, 54, 478), (58, 444, 146, 476)])
    put(im, icon, 20, 443, 32)
    label(im, 62, 466, 'LegacySync', 18, '#101418', spread=-.01)
    return im.crop((0, 268, 346, 490))


COL, GAP, LEFT = 448, 36, 150
W = LEFT + 3 * COL + 3 * GAP
rows = [('Applications', 'light', 178), ('', 'dark', 178), ("Classic's desktop", 'light', 280), ('', 'dark', 280), ("Classic's Start", '', 222)]
H = 390 + sum(h + 18 for *_, h in rows) + 60
sheet = Image.new('RGB', (W, H), '#171b22')
d = ImageDraw.Draw(sheet)
d.text((36, 30), "Which icon should LegacySync have on the X51v?", fill='#ffffff', font=font(40))
d.text((36, 84), "Shown at the X51v's real size on its own pages, light and dark. My pick is A.", fill='#aeb8c6', font=font(22))
NAMES = [('A', 'Your PC and the X51v'), ('B', 'The round arrows'), ('C', 'The X51v in the arrows')]
NOTES = ['What the app connects, as its own page shows it',
         "The mark in LegacySync's PC window, drawn after ActiveSync's",
         'The first draft from the icon set, with the real X51v']
for i, icon in enumerate(drawings()):
    x = LEFT + i * (COL + GAP)
    put(sheet, icon, x, 134, 170)
    d.text((x + 190, 150), NAMES[i][0], fill='#8fd0ff', font=font(64))
    d.text((x, 318), NAMES[i][1], fill='#ffffff', font=font(26))
    d.text((x, 350), NOTES[i], fill='#aeb8c6', font=font(16))
    y = 390
    for (where, look, h), page in zip(rows, [applications(icon, ''), applications(icon, '-dark'), desktop(icon, ''), desktop(icon, '-dark'), start(icon)]):
        sheet.paste(page, (x, y))
        if i == 0:
            for k, line in enumerate(where.split(' ') + [look] if where else [look]):
                d.text((LEFT - 14, y + 8 + k * 22), line, fill='#ffffff' if line != look else '#aeb8c6', font=font(18), anchor='ra')
        y += h + 18
d.text((36, H - 44), "On Applications it stands where Reader is now, because the page is full; Reader isn't built yet. The modern Start menu lists names only, no icons.", fill='#aeb8c6', font=font(18))
sheet.save(out, optimize=True)
print(sheet.size)
