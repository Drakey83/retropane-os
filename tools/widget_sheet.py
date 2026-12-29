"""R1146: the sheets for the Classic widgets not picked yet, one picture
each for Game, Radar, Radio and the stopwatch.

    python tools/widget_sheet.py maps          # before the preview
    RP_PREVIEW_ONLY=r1146-more cargo xtask ui-preview
    python tools/widget_sheet.py sheets OUT    # after it

The maps are cut from the Radar page's own drawings (Paper by day, Night
by night), so the widget shows what that page draws; its rain is a sample.
"""
import os
import sys

from PIL import Image, ImageDraw, ImageFont

MOCKS = "docs/design/mockups/"
PAGES = "target/ui-preview/r1146-more-%s%s.png"
# widget: its place on the page, the question, the looks, the pick and why
SHEETS = {
    "game": ((0, 36, 240, 224), "Game widget: which look?", [
        "A  Last game played, with a Play key",
        "B  One big game, tap anywhere",
        "C  A list: each game a key"],
        "My pick: A. It says what Play will start."),
    "radar": ((0, 412, 480, 600), "Radar widget: which look?", [
        "A  Map fills the glass, tap opens Radar",
        "B  Map beside the place, with Play",
        "C  Map with the last hour to drag"],
        "My pick: A. The biggest map, and one tap opens the page. The rain here is a sample."),
    "radio": ((240, 36, 480, 224), "Radio widget: which look?", [
        "A  Station picture, name and keys",
        "B  The tuner dial and keys",
        "C  Six saved stations, tap to play"],
        "My pick: C. One tap plays any of them."),
    "stopwatch": ((0, 224, 240, 412), "Stopwatch widget: which look?", [
        "A  Big digits, Stop and Lap",
        "B  A gauge, round once a minute",
        "C  Laps listed under the time"],
        "My pick: B. It matches the Battery and Memory gauges."),
}


def font(size):
    for name in ("segoeui.ttf", "DejaVuSans.ttf"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            pass
    return ImageFont.load_default()


def maps():
    os.makedirs("target/radar-mock", exist_ok=True)
    for name, page, left in (("light", "radar-maps-light.jpg", 1008), ("dark", "radar-maps-dark.jpg", 16)):
        with Image.open(MOCKS + page) as im:
            x, y = left + 12, 40 + 205
            cut = im.convert("RGB").crop((x, y, x + 456, y + 166))
        with open(f"target/radar-mock/{name}.rgb", "wb") as f:
            f.write(cut.tobytes())


def sheets(out):
    os.makedirs(out, exist_ok=True)
    for name, (box, ask, looks, pick) in SHEETS.items():
        wide = box[2] - box[0] > 240
        zoom = 1 if wide else 2
        w, h = (box[2] - box[0]) * zoom, (box[3] - box[1]) * zoom
        im = Image.new("RGB", (3 * w + 4 * 24, 110 + 2 * (h + 24) + 90), (24, 26, 30))
        d = ImageDraw.Draw(im)
        d.text((24, 16), ask, font=font(38), fill="white")
        for k, look in enumerate(looks):
            x = 24 + k * (w + 24)
            d.text((x, 72), look, font=font(24), fill=(200, 215, 235))
            for j, tail in enumerate(("", "-dark")):
                with Image.open(PAGES % ("abc"[k], tail)) as page:
                    cut = page.convert("RGB").crop(box).resize((w, h), Image.LANCZOS)
                im.paste(cut, (x, 114 + j * (h + 24)))
        d.text((24, im.height - 74), pick, font=font(30), fill=(150, 205, 255))
        im.save(os.path.join(out, f"r1146-{name}-choices.png"))


if __name__ == "__main__":
    if sys.argv[1:] == ["maps"]:
        maps()
    elif len(sys.argv) == 3 and sys.argv[1] == "sheets":
        sheets(sys.argv[2])
    else:
        sys.exit(__doc__)
