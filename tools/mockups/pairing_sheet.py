"""R638's sheet: Wireless's pairing page (ADR-0033 P3) at each stage, as
`cargo xtask ui-preview` drew it from the app itself
(RP_PREVIEW_ONLY=wireless-pair), light above, dark below, captioned, into
docs/design/mockups/wireless/pairing-sheet.jpg.

    RP_PREVIEW_ONLY=wireless-pair cargo xtask ui-preview
    python tools/mockups/pairing_sheet.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = root / 'target/ui-preview'
STAGES = [
    ('wireless-pair-1-notice', '1 the notice, every time'),
    ('wireless-pair-2-keyboard-pin', '2 a keyboard: 16 fresh digits'),
    ('wireless-pair-3-trying', '3 a mouse: the fixed PINs tried'),
    ('wireless-pair-4-its-pin', '4 none fit: its own PIN'),
    ('wireless-pair-5-paired', '5 paired'),
    ('wireless-pair-6-wrong', '6 a keyboard mistyped: again'),
]
TILES = [(n, c) for n, c in STAGES] + [(n + '-dark', c + ' (dark)') for n, c in STAGES]
COLS, S, CAP, PAD = 6, 0.5, 30, 10
tw, th = int(480 * S), int(640 * S)
rows = (len(TILES) + COLS - 1) // COLS
TITLE = 44
sheet = Image.new('RGB', (COLS * (tw + PAD) + PAD, TITLE + rows * (th + CAP + PAD) + PAD), (236, 239, 244))
d = ImageDraw.Draw(sheet)
font = ImageFont.truetype('arial.ttf', 15)
big = ImageFont.truetype('arial.ttf', 22)
d.text((PAD, 10), 'Wireless: pairing a keyboard, mouse or headset (ADR-0033 P3), the app as built', fill=(20, 24, 30), font=big)
for i, (name, cap) in enumerate(TILES):
    x = PAD + (i % COLS) * (tw + PAD)
    y = TITLE + PAD + (i // COLS) * (th + CAP + PAD)
    d.text((x, y + 6), cap, fill=(20, 24, 30), font=font)
    sheet.paste(Image.open(src / f'{name}.png').convert('RGB').resize((tw, th), Image.LANCZOS), (x, y + CAP))
out = root / 'docs/design/mockups/wireless/pairing-sheet.jpg'
sheet.save(out, quality=86)
print(out)
