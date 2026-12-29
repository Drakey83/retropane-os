"""A made-up MRMS file for the relay's test (RpMrms.cs): the bucket's format
(GRIB2, a 16-bit gray PNG inside, gzipped) on a small grid, written here
independently of the reader, so the two check each other.

A tenth of a degree a point from 55 N, 130 W, 700 x 350 (MRMS's own corner
and span at a tenth of its fineness). Rain by longitude in the box 45-50 N,
125-118 W: 1 mm/h west of 122.5 W, 30 mm/h east of it; no radar (-3) south
of 25 N; dry elsewhere.

    python -I tools/maps/mrms_sample.py

writes shell/weather/tests/data/mrms-made-up.grib2.gz.
"""

import gzip
import io
import struct
from pathlib import Path

from PIL import Image

NI, NJ, STEP = 700, 350, 0.1
OUT = Path(__file__).resolve().parents[2] / "shell/weather/tests/data/mrms-made-up.grib2.gz"


def rate(lat, lon):
    if lat < 25:
        return -3.0
    if 45 <= lat <= 50 and -125 <= lon <= -118:
        return 1.0 if lon < -122.5 else 30.0
    return 0.0


def section(n, body):
    return struct.pack(">IB", len(body) + 5, n) + body


def main():
    # value = (R + X * 2^0) / 10^1, R = -30: -3.0 is stored as 0
    px = b"".join(
        struct.pack("<H", round(rate(55 - j * STEP, -130 + i * STEP) * 10 + 30))
        for j in range(NJ)
        for i in range(NI)
    )
    png = io.BytesIO()
    Image.frombytes("I;16", (NI, NJ), px).save(png, "PNG")
    u = lambda deg: round(deg * 1e6)
    grid = struct.pack(">BIBBH", 0, NI * NJ, 0, 0, 0)
    grid += struct.pack(">BBIBIBI", 1, 0, 6367470, 0, 0, 0, 0)
    grid += struct.pack(">IIII", NI, NJ, 0, 0xFFFFFFFF)
    grid += struct.pack(">IIBII", u(55), u(230), 48, u(55 - (NJ - 1) * STEP), u(230 + (NI - 1) * STEP))
    grid += struct.pack(">IIB", u(STEP), u(STEP), 0)
    rep = struct.pack(">IHfHHBB", NI * NJ, 41, -30.0, 0, 1, 16, 0)
    body = section(1, bytes(16)) + section(3, grid) + section(4, bytes(29)) + section(5, rep)
    body += section(6, b"\xff") + section(7, png.getvalue()) + b"7777"
    head = b"GRIB" + bytes([0, 0, 209, 2]) + struct.pack(">Q", 16 + len(body))
    OUT.write_bytes(gzip.compress(head + body, 9, mtime=0))
    print(OUT.name, OUT.stat().st_size, "bytes")


if __name__ == "__main__":
    main()
