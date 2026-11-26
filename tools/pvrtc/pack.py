"""R425: the card's PVRTC textures (rp-xash/tex-pvrtc.bin), compressed on
the PC from the owner's WADs for the maps given. Usage:
python tools/pvrtc/pack.py <valve folder> <out file> <map glob> [...]
python tools/pvrtc/pack.py --kit <valve folder> <cache folder>

--kit (R429, what `cargo xtask xash-kit` runs): every map in the valve
folder's maps, into <cache folder>/tex-pvrtc.bin, built only when its key
changed: the SHA-256 of these tools and of every WAD and map. Rule 0: the
textbook build keys on file times alone (make) or hashes every input every
time; ours hashes a file again only when its size or time changed
(stamps.json), so a kit over the card reader (6 min 42 s to hash and
pack every WAD and map, ~1.3 MB/s) reads nothing (0.5 s) when nothing
changed, and an edit that keeps the time still can't slip through a
content key unseen once its size moves. Prints the file's path last.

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
import hashlib
import json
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


def pack(valve, out, maps):
    conflicts = set()
    wads = hltex.wad_textures(valve, conflicts)
    want = set()
    nmaps = 0
    for pattern in maps:
        for path in sorted(glob.glob(os.path.join(valve, 'maps', pattern + '.bsp'))):
            used, _ = hltex.map_textures(path)
            want |= {n for n, _ in used}
            nmaps += 1
    if conflicts & want:
        print('%d named alike in two WADs with different texels stay 16-bit: %s' % (
            len(conflicts & want), ', '.join(sorted(conflicts & want))), flush=True)
    jobs = sorted((n, wads[n]) for n in want
                  if n in wads and n not in conflicts and not n.startswith(SKIP_PREFIX))
    print('%d textures from %d maps' % (len(jobs), nmaps), flush=True)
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
    tmp = out + '.part'
    with open(tmp, 'wb') as f:
        f.write(b'RPPVR1\0\0' + struct.pack('<II', len(done), 0))
        f.write(b''.join(entries))
        f.write(b''.join(data))
    os.replace(tmp, out)
    worst = sorted(done, key=lambda d: d[4])[:5]
    print('%s: %d textures, %d KiB (index %d KiB); worst base levels: %s' % (
        out, len(done), at >> 10, (ENTRY * len(done)) >> 10, ', '.join('%s %.1f dB' % (d[0], d[4]) for d in worst)))


def _sha(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for block in iter(lambda: f.read(1 << 20), b''):
            h.update(block)
    return h.hexdigest()


def kit_key(valve, cache):
    """The key of the textures the kit needs: these tools' bytes and every
    WAD's and map's SHA-256, each hashed again only when its size or time
    changed since stamps.json."""
    stamps_path = os.path.join(cache, 'stamps.json')
    try:
        with open(stamps_path, encoding='utf-8') as f:
            stamps = json.load(f)
    except (OSError, ValueError):
        stamps = {}
    key = hashlib.sha256()
    here = os.path.dirname(os.path.abspath(__file__))
    for tool in ('pack.py', 'pvrtc.py', 'hltex.py'):
        key.update(_sha(os.path.join(here, tool)).encode() + b'\n')
    wads = sorted(glob.glob(os.path.join(valve, '*.wad')))
    maps = sorted(glob.glob(os.path.join(valve, 'maps', '*.bsp')))
    if not wads or not maps:
        # an unmounted card or a wrong folder: never an empty file (run
        # 2026-11-26: the card reader gone, a 0-texture file built, which
        # would have brought back R425's 2-3 fps climb unseen)
        sys.exit('pack.py --kit: %s has %d WADs and %d maps: not the game folder (is the card there?)' % (
            valve, len(wads), len(maps)))
    files = wads + maps
    fresh = {}
    hashed = 0
    for path in files:
        rel = os.path.relpath(path, valve).replace(os.sep, '/').lower()
        st = os.stat(path)
        old = stamps.get(rel)
        if old and old[0] == st.st_size and old[1] == st.st_mtime_ns:
            sha = old[2]
        else:
            sha = _sha(path)
            hashed += 1
        fresh[rel] = [st.st_size, st.st_mtime_ns, sha]
        key.update(('%s %d %s\n' % (rel, st.st_size, sha)).encode())
    if fresh != stamps:
        with open(stamps_path, 'w', encoding='utf-8', newline='\n') as f:
            json.dump(fresh, f, indent=0, sort_keys=True)
    return key.hexdigest(), len(files), hashed


def kit(valve, cache):
    os.makedirs(cache, exist_ok=True)
    out = os.path.join(cache, 'tex-pvrtc.bin')
    key_path = os.path.join(cache, 'key.txt')
    key, files, hashed = kit_key(valve, cache)
    try:
        with open(key_path, encoding='utf-8') as f:
            old = f.read().strip()
    except OSError:
        old = ''
    if old == key and os.path.isfile(out):
        print('tex-pvrtc.bin reused: %d WADs and maps unchanged (%d hashed again)' % (files, hashed), flush=True)
    else:
        if os.path.exists(key_path):
            os.remove(key_path)
        print('tex-pvrtc.bin built: %d WADs and maps (%d hashed), every map' % (files, hashed), flush=True)
        pack(valve, out, ['*'])
        with open(key_path, 'w', encoding='utf-8', newline='\n') as f:
            f.write(key + '\n')
    print(out)


def main():
    if sys.argv[1:2] == ['--kit']:
        valve, cache = sys.argv[2:4]
        kit(valve, cache)
    else:
        valve, out, *maps = sys.argv[1:]
        pack(valve, out, maps)


if __name__ == '__main__':
    main()
