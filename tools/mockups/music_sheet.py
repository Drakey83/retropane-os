"""R708's sheet: the music player's looks as `cargo xtask ui-preview` drew
them (RP_PREVIEW_ONLY=music-), captioned, into
docs/design/mockups/music/music-sheet.jpg.

    RP_PREVIEW_ONLY=music- cargo xtask ui-preview
    python tools/mockups/music_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
LOOKS = [
    ('music-m1-record', 'M1 Record'),
    ('music-m2-meters', 'M2 Meters'),
    ('music-m3-library', 'M3 Library first'),
    ('music-w1-classic-large', 'W1 Classic widget, large'),
    ('music-w2-classic-small', 'W2 Classic widget, small'),
]
TILES = [(n, f'{c} (light)') for n, c in LOOKS] + [(f'{n}-dark', f'{c} (dark)') for n, c in LOOKS]
COLS, S, CAP, PAD = 5, 0.6, 34, 12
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
out = root / 'docs/design/mockups/music/music-sheet.jpg'
sheet.save(out, quality=88)
print(out)
