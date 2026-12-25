"""R1105: the video player's looks for the owner's pick, two sheets in
docs/design/mockups/film/ from ui-preview's PNGs.

    RP_PREVIEW_ONLY=film- cargo xtask ui-preview
    python tools/mockups/film_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src, out = root / 'target/ui-preview', root / 'docs/design/mockups/film'
out.mkdir(parents=True, exist_ok=True)
title_font = ImageFont.truetype('arial.ttf', 28)
font = ImageFont.truetype('arial.ttf', 20)
cap, pad, head = 38, 14, 52


def sheet(file, title, rows, w, h):
    cols = max(len(r) for r in rows)
    img = Image.new('RGB', (cols * (w + pad) + pad, head + len(rows) * (h + cap + pad) + pad), (236, 239, 244))
    d = ImageDraw.Draw(img)
    d.text((pad, 12), title, fill=(20, 24, 30), font=title_font)
    for r, tiles in enumerate(rows):
        for i, (name, words) in enumerate(tiles):
            x, y = pad + i * (w + pad), head + pad + r * (h + cap + pad)
            d.text((x, y + 8), words, fill=(20, 24, 30), font=font)
            img.paste(Image.open(src / f'{name}.png').convert('RGB'), (x, y + cap))
    img.save(out / file, quality=92)
    print(out / file, img.size)


PAGES = [
    ('film-a-theater', 'A  Theater: lit by the film, glass floor'),
    ('film-b-edge', 'B  Edge to edge, the other films under it'),
    ('film-c-shelf', 'C  Shelf: films in clear cases'),
    ('film-d-strip', 'D  Film strip: drag it to wind'),
]
sheet('film-page.jpg', 'The video player (R1105): A, B, C or D',
      [[(n + s, f'{w}, {look}') for n, w in PAGES] for s, look in (('', 'light'), ('-dark', 'dark'))], 480, 640)
sheet('film-full.jpg', 'Full screen, held turned, just after a tap (R1105): 1, 2 or 3; the controls go away by themselves',
      [[('film-full-1', '1  One glass bar'), ('film-full-2', '2  The film strip'), ('film-full-3', '3  Large keys in the middle')]], 640, 480)
