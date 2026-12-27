"""R493's sheet: the Games page's looks as `cargo xtask ui-preview` drew
them (RP_PREVIEW_ONLY=games-), captioned, into
docs/design/mockups/games/games-sheet.jpg.

    RP_PREVIEW_ONLY=games- cargo xtask ui-preview
    python tools/mockups/games_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
TILES = [
    ('games-s1-page', 'S1 the Games page (light)'),
    ('games-s2-opened', 'S2 the folder opened (light)'),
    ('games-s3-classic', 'S3 Classic: Programs > Games'),
    ('games-s1-page-dark', 'S1 the Games page (dark)'),
    ('games-s2-opened-dark', 'S2 the folder opened (dark)'),
    ('games-s3-classic-dark', 'S3 Classic (dark): black bars'),
]
COLS, S, CAP, PAD = 3, 0.6, 34, 12
tw, th = int(480 * S), int(640 * S)
rows = (len(TILES) + COLS - 1) // COLS
sheet = Image.new('RGB', (COLS * (tw + PAD) + PAD, rows * (th + CAP + PAD) + PAD), (236, 239, 244))
d = ImageDraw.Draw(sheet)
font = ImageFont.truetype('arial.ttf', 17)
for i, (name, cap) in enumerate(TILES):
    x = PAD + (i % COLS) * (tw + PAD)
    y = PAD + (i // COLS) * (th + CAP + PAD)
    d.text((x, y + 6), cap, fill=(20, 24, 30), font=font)
    sheet.paste(Image.open(src / f'{name}.png').convert('RGB').resize((tw, th), Image.LANCZOS), (x, y + CAP))
out = root / 'docs/design/mockups/games/games-sheet.jpg'
sheet.save(out, quality=86)
print(out)

# The carousel's sheet is drawn by tools/mockups/carousel_3d.py.
