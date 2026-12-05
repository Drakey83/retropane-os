"""R493's sheet: the Games page's looks as `cargo xtask ui-preview` drew
them (RP_PREVIEW_ONLY=games- and =carousel-), captioned, into
docs/design/mockups/games/games-sheet.jpg.

    RP_PREVIEW_ONLY=games- cargo xtask ui-preview
    python tools/mockups/games_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
TILES = [
    ('games-g1-cards', 'G1 cards (light)'),
    ('games-g2-grid', 'G2 SPB grid (light)'),
    ('games-g3-hero', 'G3 hero + rows (light)'),
    ('games-classic', 'Classic (light): blue bars'),
    ('games-g1-cards-dark', 'G1 cards (dark)'),
    ('games-g2-grid-dark', 'G2 SPB grid (dark)'),
    ('games-g3-hero-dark', 'G3 hero + rows (dark)'),
    ('games-classic-dark', 'Classic (dark): black bars'),
]
COLS, S, CAP, PAD = 4, 0.6, 34, 12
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

# The carousel's concepts (R491), one sheet of their own.
CAROUSEL = [
    ('carousel-c1-black', 'C1 black stage'),
    ('carousel-c2-smoked', 'C2 smoked, our wallpaper'),
    ('carousel-c3-turning', 'C3 mid-turn, pulled back'),
]
sheet = Image.new('RGB', (3 * (tw + PAD) + PAD, th + CAP + 2 * PAD), (236, 239, 244))
d = ImageDraw.Draw(sheet)
for i, (name, cap) in enumerate(CAROUSEL):
    x = PAD + i * (tw + PAD)
    d.text((x, PAD + 6), cap, fill=(20, 24, 30), font=font)
    sheet.paste(Image.open(src / f'{name}.png').convert('RGB').resize((tw, th), Image.LANCZOS), (x, PAD + CAP))
out = root / 'docs/design/mockups/games/carousel-sheet.jpg'
sheet.save(out, quality=86)
print(out)
