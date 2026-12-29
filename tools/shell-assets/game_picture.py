"""A game's picture for the Games card (R682): `picture out.565 [left top right bottom]`.

The Games card reads one file a game: 448 x 280, then 144 x 84, both 16 bits a
pixel (RGB565, little-endian), dithered. It is made on the PC from the game's
own files or a frame of it, and lives beside the game on the card
(`Ports/<game>/title.565`), never in the OS or the repository.

Iterate, don't imitate (rule 0): a launcher keeps box art and scales it on the
device. Ours is cut and scaled once here (Lanczos), at the two sizes shown, so
the X51v reads a small file straight into the screen's own depth.
"""

import sys

import numpy as np
from PIL import Image

SIZES = ((448, 280), (144, 84))
BAYER = np.array([[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]])


def fit(img, w, h):
    k = max(w / img.width, h / img.height)
    img = img.resize((round(img.width * k), round(img.height * k)), Image.LANCZOS)
    x, y = (img.width - w) // 2, (img.height - h) // 2
    return img.crop((x, y, x + w, y + h))


def rgb565(img):
    a = np.asarray(img, dtype=np.int32)
    t = np.tile(BAYER, (img.height // 4 + 1, img.width // 4 + 1))[: img.height, : img.width]
    r = np.minimum(a[..., 0] + t // 2, 255) >> 3
    g = np.minimum(a[..., 1] + t // 4, 255) >> 2
    b = np.minimum(a[..., 2] + t // 2, 255) >> 3
    return (r << 11 | g << 5 | b).astype("<u2").tobytes()


def main():
    img = Image.open(sys.argv[1]).convert("RGB")
    if len(sys.argv) > 3:
        img = img.crop(tuple(int(v) for v in sys.argv[3:7]))
    out = b"".join(rgb565(fit(img, *s)) for s in SIZES)
    assert len(out) == sum(w * h * 2 for w, h in SIZES)
    with open(sys.argv[2], "wb") as f:
        f.write(out)


if __name__ == "__main__":
    main()
