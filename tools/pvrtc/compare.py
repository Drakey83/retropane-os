"""R425: c2a5g's most used wall textures as the game draws them today
(RGB565) beside PVRTC 4 bpp, for the owner's eye. Usage:
python tools/pvrtc/compare.py <valve folder> <map name> <out folder>
"""

import os
import sys
import time

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, os.path.dirname(__file__))
import hltex  # noqa: E402
import pvrtc  # noqa: E402

SKIP = ('sky', 'aaatrigger', 'clip', 'null', 'origin', 'black', 'hint', 'skip')


def pow2(n):
    p = 8
    while p < n:
        p *= 2
    return p


def main():
    valve, mapname, out = sys.argv[1:4]
    os.makedirs(out, exist_ok=True)
    used, embedded = hltex.map_textures(os.path.join(valve, 'maps', mapname + '.bsp'))
    wads = hltex.wad_textures(valve)
    rows, said = [], []
    for name, faces in used:
        if len(rows) == 8:
            break
        if name.startswith(('!', '+', '{')) or any(name.startswith(s) for s in SKIP):
            continue
        m = embedded.get(name) or wads.get(name)
        if m is None:
            continue
        rgb = hltex.miptex_rgb(m)
        h, w = rgb.shape[:2]
        side = min(max(pow2(w), pow2(h)), 256)
        sq = np.asarray(Image.fromarray(rgb).resize((side, side), Image.BILINEAR))
        t0 = time.time()
        qa, qb, mod = pvrtc.encode(sq)
        dec = np.clip(pvrtc.decode(qa, qb, mod), 0, 255)
        today = pvrtc.to_rgb565(sq)
        p_pvr, p_565 = pvrtc.psnr(dec, sq), pvrtc.psnr(today, sq)
        said.append('%-16s %4d faces  %3dx%-3d -> %d  RGB565 %.1f dB  PVRTC %.1f dB  (%.1f s)' % (
            name, faces, w, h, side, p_565, p_pvr, time.time() - t0))
        print(said[-1], flush=True)
        rows.append((name, today, dec))
    scale, gap = 3, 12
    cell = 128 * scale
    sheet = Image.new('RGB', (2 * cell + 3 * gap, len(rows) * (cell + 24) + gap), (24, 24, 24))
    dr = ImageDraw.Draw(sheet)
    for k, (name, today, dec) in enumerate(rows):
        y = gap + k * (cell + 24)
        for j, (img, label) in enumerate(((today, 'today (RGB565)'), (dec, 'PVRTC 4 bpp'))):
            im = Image.fromarray(img.astype(np.uint8))
            im = im.resize((128, 128), Image.BILINEAR) if im.size[0] > 128 else im
            im = im.resize((cell, cell), Image.NEAREST)
            x = gap + j * (cell + gap)
            sheet.paste(im, (x, y + 20))
            dr.text((x, y + 4), '%s - %s' % (name, label), fill=(255, 255, 0))
    path = os.path.join(out, mapname + '-pvrtc.png')
    sheet.save(path)
    with open(os.path.join(out, mapname + '-pvrtc.txt'), 'w', newline='\n') as f:
        f.write('\n'.join(said) + '\n')
    print(path)


if __name__ == '__main__':
    main()
