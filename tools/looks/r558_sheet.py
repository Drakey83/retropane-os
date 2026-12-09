"""R558: the three notice styles (A the slot over the orb, B a toast above
the bar, C the whole bar for two seconds), light over dark, captioned, from
`cargo xtask ui-preview`'s renders (RP_PREVIEW_ONLY=r558).

usage: r558_sheet.py <preview dir> <out.png>
"""
import sys
from PIL import Image, ImageDraw, ImageFont

src, out = sys.argv[1], sys.argv[2]
ways = [
    ("r558-notice-a-slot", "A  As built: in the slot, over the orb"),
    ("r558-notice-b-toast", "B  A toast just above the bar"),
    ("r558-notice-c-bar", "C  The whole bar for two seconds"),
]
W, H, CAP, GAP = 480, 640, 44, 16
sheet = Image.new("RGB", (3 * W + 4 * GAP, 2 * (H + CAP) + 3 * GAP), (24, 26, 30))
d = ImageDraw.Draw(sheet)
try:
    font = ImageFont.truetype("arial.ttf", 22)
except OSError:
    font = ImageFont.load_default()
for col, (name, cap) in enumerate(ways):
    for row, suffix in enumerate(["", "-dark"]):
        x = GAP + col * (W + GAP)
        y = GAP + row * (H + CAP + GAP)
        look = "light" if suffix == "" else "dark"
        d.text((x, y + 10), f"{cap} ({look})", fill=(235, 238, 242), font=font)
        sheet.paste(Image.open(f"{src}/{name}{suffix}.png").convert("RGB"), (x, y + CAP))
sheet.save(out)
