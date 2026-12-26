"""R1013 and R1014: internet radio's looks for the owner's pick, two sheets
in docs/design/mockups/music/ from ui-preview's PNGs (each look light over
dark).

    RP_PREVIEW_ONLY=radio- cargo xtask ui-preview
    python tools/mockups/radio_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src, out = root / 'target/ui-preview', root / 'docs/design/mockups/music'
title_font = ImageFont.truetype('arial.ttf', 28)
font = ImageFont.truetype('arial.ttf', 20)

SHEETS = [
    ('radio-hero.jpg', 'Internet radio in the hero (R1013): which sleeve when a station has no logo of its own', [
        ('radio-h1-dial', 'H1  A radio\'s lit dial'),
        ('radio-h2-broadcast', 'H2  A mast and its waves'),
        ('radio-h3-logo', 'H3  The station\'s own logo'),
    ]),
    ('radio-finder.jpg', 'Finding a station (R1014): F1, F2 or F3; the search is the same in all three', [
        ('radio-f1-popular', 'F1  Lists: most played'),
        ('radio-f1-genres', 'F1  Lists: genres'),
        ('radio-f2-shelf', 'F2  A genre as sleeves'),
        ('radio-f3-dial', 'F3  One dial'),
        ('radio-s-search', 'Search (all three)'),
    ]),
]

cap, pad, head = 38, 14, 52
for file, title, tiles in SHEETS:
    cols = len(tiles)
    img = Image.new('RGB', (cols * (480 + pad) + pad, head + 2 * (640 + cap + pad) + pad), (236, 239, 244))
    d = ImageDraw.Draw(img)
    d.text((pad, 12), title, fill=(20, 24, 30), font=title_font)
    for r, (suffix, look) in enumerate((('', 'light'), ('-dark', 'dark'))):
        for i, (name, words) in enumerate(tiles):
            x, y = pad + i * (480 + pad), head + pad + r * (640 + cap + pad)
            d.text((x, y + 8), f'{words}, {look}', fill=(20, 24, 30), font=font)
            img.paste(Image.open(src / f'{name}{suffix}.png').convert('RGB'), (x, y + cap))
    img.save(out / file, quality=92)
    print(out / file, img.size)
