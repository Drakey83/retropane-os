"""R940, A as picked, its line's ends rounded (R1145): LegacySync's first
page with the PC there and away, in both looks
(`RP_PREVIEW_ONLY=r940-sync-a cargo xtask ui-preview` draws them)."""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[2]
F = ImageFont.truetype("C:/Windows/Fonts/segoeuib.ttf", 26)
W, H, G, T = 480, 640, 20, 48
im = Image.new("RGB", (4 * W + 5 * G, H + G + T), "#1b1f24")
d = ImageDraw.Draw(im)
for i, (n, word) in enumerate((("-dark", "Docked"), ("", "Docked"), ("-away-dark", "PC away"), ("-away", "PC away"))):
    x = G + i * (W + G)
    d.text((x, 6), word, "#fff", F)
    im.paste(Image.open(ROOT / f"target/ui-preview/r940-sync-a-link{n}.png").convert("RGB").resize((W, H)), (x, T))
im.save(ROOT / "docs/design/mockups/r940/a-link.png")
