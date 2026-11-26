"""Half-Life's wall textures for the PVRTC comparison (R425): a map's
textures by how many faces use them, read from the map and the game's WAD
files (the owner's own copy, read only; nothing of it goes into the repo).
"""

import glob
import os
import struct
from collections import Counter

import numpy as np


def _lump(d, i):
    return struct.unpack('<II', d[4 + 8 * i:12 + 8 * i])


def map_textures(bsp_path):
    """[(name, faces using it)] most used first, and the map's own
    embedded textures {name: bytes of the miptex}."""
    d = open(bsp_path, 'rb').read()
    toff, _ = _lump(d, 2)
    n = struct.unpack('<i', d[toff:toff + 4])[0]
    offs = struct.unpack('<%di' % n, d[toff + 4:toff + 4 + 4 * n])
    names, embedded = [], {}
    for o in offs:
        if o < 0:
            names.append(None)
            continue
        m = toff + o
        name = d[m:m + 16].split(b'\0')[0].decode('latin1').lower()
        names.append(name)
        w, h, o0 = struct.unpack('<III', d[m + 16:m + 28])
        if o0:
            embedded[name] = d[m:]
    ioff, ilen = _lump(d, 6)  # texinfo: 40 bytes, miptex index at 32
    tex_of_info = [struct.unpack('<i', d[ioff + 40 * k + 32:ioff + 40 * k + 36])[0] for k in range(ilen // 40)]
    foff, flen = _lump(d, 7)  # faces: 20 bytes, texinfo at 10 (short)
    count = Counter()
    for k in range(flen // 20):
        ti = struct.unpack('<h', d[foff + 20 * k + 10:foff + 20 * k + 12])[0]
        t = tex_of_info[ti] if 0 <= ti < len(tex_of_info) else -1
        if 0 <= t < len(names) and names[t]:
            count[names[t]] += 1
    return count.most_common(), embedded


def wad_textures(folder, conflicts=None):
    """{name: bytes of the miptex} from every WAD3 in the game folder (the
    first WAD's, in name order). A name two WADs hold with different
    texels (the owner's halflife.wad and xeno.wad: black, sunbeam) goes
    into `conflicts` when one is given: which one the engine draws
    depends on the map's WAD list, which a file keyed by name can't."""
    out = {}
    for path in sorted(glob.glob(os.path.join(folder, '*.wad'))):
        d = open(path, 'rb').read()
        if d[:4] != b'WAD3':
            continue
        num, info = struct.unpack('<ii', d[4:12])
        for k in range(num):
            e = d[info + 32 * k:info + 32 * k + 32]
            pos, disk, size, typ, comp = struct.unpack('<iiibb', e[:14])
            name = e[16:32].split(b'\0')[0].decode('latin1').lower()
            if typ == 0x43 and comp == 0:
                m = d[pos:pos + disk]
                if conflicts is not None and name in out and out[name][16:] != m[16:]:
                    conflicts.add(name)
                out.setdefault(name, m)
    return out


def miptex_rgb(m):
    """A miptex (name, size, four levels, palette) to its full-size RGB."""
    w, h, o0, o1, o2, o3 = struct.unpack('<IIIIII', m[16:40])
    pix = np.frombuffer(m[o0:o0 + w * h], np.uint8).reshape(h, w)
    pal_at = o3 + (w // 8) * (h // 8) + 2
    pal = np.frombuffer(m[pal_at:pal_at + 768], np.uint8).reshape(256, 3)
    return pal[pix]
