"""R708: the four treatments of the picked layout (A2) on one sheet,
docs/design/mockups/music/music-choices.jpg, from ui-preview's PNGs.

    RP_PREVIEW_ONLY=music-a2 cargo xtask ui-preview
    python tools/mockups/music_choices.py
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

root = pathlib.Path(__file__).resolve().parent.parent.parent
src, out = root / 'target/ui-preview', root / 'docs/design/mockups/music'
font = ImageFont.truetype('arial.ttf', 20)
TILES = [
    ('music-a2-stage', '1  Black glass'),
    ('music-a2-blue', '2  Media Center blue'),
    ('music-a2-silver', '3  Silver and chrome'),
    ('music-a2-hifi', '4  Hi-fi shelf'),
]
cap, pad = 38, 14
img = Image.new('RGB', (4 * (480 + pad) + pad, 2 * (640 + cap + pad) + pad), (236, 239, 244))
d = ImageDraw.Draw(img)
for r, (suffix, look) in enumerate((('-dark', 'dark'), ('', 'light'))):
    for i, (name, words) in enumerate(TILES):
        x, y = pad + i * (480 + pad), pad + r * (640 + cap + pad)
        d.text((x, y + 8), f'{words} ({look})', fill=(20, 24, 30), font=font)
        img.paste(Image.open(src / f'{name}{suffix}.png').convert('RGB'), (x, y + cap))
img.save(out / 'music-choices.jpg', quality=92)
print(out / 'music-choices.jpg', img.size)
