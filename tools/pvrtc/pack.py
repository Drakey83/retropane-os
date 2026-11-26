"""R425: the card's PVRTC textures (rp-xash/tex-pvrtc.bin), compressed on
the PC from the owner's WADs for the maps given. Usage:
python tools/pvrtc/pack.py <valve folder> <out file> <map glob> [...]

The file (little endian): "RPPVR1\\0\\0", the count, 0; then a 36-byte entry
a texture, sorted by name (name[16] lower case, side u16, levels u8, 0,
offset u32 from the file's start, bytes u32, 0 u32 x2); then each
texture's chain, the base first and each smaller level after (the 2700G's
order, emulator.md "Mipmaps (version 25)"), down to 8 x 8, every level's
blocks as `pvrtc.pack_blocks` writes them. The texels are each source
colour truncated to RGB565 first, as ref_soft's R_TexLevel makes them, so
the compressed walls aim at exactly what the game draws today.
"""

import glob
import os
import struct
import sys
from multiprocessing import Pool

import numpy as np
from PIL import Image

sys.path.insert(0, os.path.dirname(__file__))
import hltex  # noqa: E402
import pvrtc  # noqa: E402

MIN_DB = 32.0
# one index entry: name[16], side u16, levels u8, 0 u8, offset, bytes, 0, 0 (u32 each)
ENTRY = struct.calcsize('<16sHBBIIII')
assert ENTRY == 36
SKIP_PREFIX = ('{', '!', '+', '-', 'sky', 'aaatrigger', 'clip', 'null', 'origin', 'hint', 'skip')


def side_of(w, h):
    s = 8
    while s < max(w, h):
        s *= 2
    return min(s, 256)


def levels_rgb(m):
    """The miptex's four stored levels as RGB arrays."""
    w, h, *offs = struct.unpack('<IIIIII', m[16:40])
    pal_at = offs[3] + (w // 8) * (h // 8) + 2
    pal = np.frombuffer(m[pal_at:pal_at + 768], np.uint8).reshape(256, 3)
    out = []
    for k in range(4):
        lw, lh = max(w >> k, 1), max(h >> k, 1)
        pix = np.frombuffer(m[offs[k]:offs[k] + lw * lh], np.uint8).reshape(lh, lw)
        out.append(pal[pix])
    return w, h, out


def truncate565(img):
    img = img.astype(np.int64)
    r, g, b = img[..., 0] >> 3, img[..., 1] >> 2, img[..., 2] >> 3
    return np.stack([r * 8 + r // 4, g * 4 + g // 16, b * 8 + b // 4], -1).astype(np.uint8)


def one(job):
    name, m = job
    w, h, lv = levels_rgb(m)
    side = side_of(w, h)
    chain, levels, err = [], 0, []
    s = side
    while s >= 8:
        k = min(levels, 3)
        src = Image.fromarray(lv[k])
        img = truncate565(np.asarray(src.resize((s, s), Image.BILINEAR if levels < 4 else Image.BOX)))
        qa, qb, mod = pvrtc.encode(img, passes=3)
        err.append(pvrtc.psnr(np.clip(pvrtc.decode(qa, qb, mod), 0, 255), img))
        chain.append(pvrtc.pack_blocks(qa, qb, mod).tobytes())
        levels += 1
        s //= 2
    return name, side, levels, b''.join(chain), err[0]


def main():
    valve, out, *maps = sys.argv[1:]
    wads = hltex.wad_textures(valve)
    want = set()
    for pattern in maps:
        for path in glob.glob(os.path.join(valve, 'maps', pattern + '.bsp')):
            used, _ = hltex.map_textures(path)
            want |= {n for n, _ in used}
    jobs = sorted((n, wads[n]) for n in want if n in wads and not n.startswith(SKIP_PREFIX))
    print('%d textures from %d maps' % (len(jobs), len(maps)), flush=True)
    with Pool() as pool:
        done = pool.map(one, jobs, chunksize=1)
    # each texture on its measured quality: one PVRTC can't hold within
    # MIN_DB of today's (sharp edges: signs, lights) stays 16-bit, as now
    kept = [d for d in done if d[4] >= MIN_DB]
    left = sorted(done, key=lambda d: d[4])[:len(done) - len(kept)]
    print('%d under %.0f dB stay 16-bit: %s' % (len(left), MIN_DB, ', '.join('%s %.1f' % (d[0], d[4]) for d in left)), flush=True)
    done = kept
    head = 16 + ENTRY * len(done)
    entries, data, at = [], [], head
    for name, side, levels, chain, p in done:
        entries.append(struct.pack('<16sHBBIIII', name.encode('latin1')[:15].ljust(16, b'\0'), side, levels, 0, at, len(chain), 0, 0))
        data.append(chain)
        at += len(chain)
    with open(out, 'wb') as f:
        f.write(b'RPPVR1\0\0' + struct.pack('<II', len(done), 0))
        f.write(b''.join(entries))
        f.write(b''.join(data))
    worst = sorted(done, key=lambda d: d[4])[:5]
    print('%s: %d textures, %d KiB; worst base levels: %s' % (
        out, len(done), at >> 10, ', '.join('%s %.1f dB' % (d[0], d[4]) for d in worst)))


if __name__ == '__main__':
    main()
