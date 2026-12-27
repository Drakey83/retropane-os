"""R180's sheet: the Classic desktop's concepts as `cargo xtask ui-preview`
drew them (RP_PREVIEW_ONLY=classic-), captioned, into
docs/design/mockups/classic/r180-sheet.jpg.

    RP_PREVIEW_ONLY=classic- cargo xtask ui-preview
    python tools/mockups/classic_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
TILES = [
    ('classic-desk-b1-blue', 'B1 blue glass bars (light look)'),
    ('classic-desk-b1-blue-dark', 'B1 blue glass bars (dark look)'),
    ('classic-desk-b2-black-dark', 'B2 black glass bars'),
    ('classic-desk-b3-shared-dark', "B3 Modern's bars kept"),
    ('classic-s0-switch', 'S0 the switch in Settings'),
    ('classic-start-s1-wm5', 'Start S1: WM5 list + find line'),
    ('classic-start-s2-xp', 'Start S2: XP two columns'),
    ('classic-start-s3-vista', 'Start S3: Vista column + search'),
    ('classic-widget-w2-small', 'W2 small widget'),
    ('classic-widget-w3-gadgets', 'W3 gadget column'),
    ('classic-d2-icon-menu', 'D2 tap and hold an icon'),
    ('classic-d3-moving', 'D3 moving, the grid shown'),
    ('classic-d4-desktop-menu', "D4 the desktop's menu"),
]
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
out = root / 'docs/design/mockups/classic/r180-sheet.jpg'
sheet.save(out, quality=86)
print(out, sheet.size, out.stat().st_size)
