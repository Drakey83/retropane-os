"""R428: the card's model detail levels (rp-xash/mdl-lod.bin), made on the
PC from the owner's models. Usage:

python tools/mdllod/pack.py --kit <valve folder> <cache folder>
python tools/mdllod/pack.py --selftest   (the guard tests, run before every --kit)

--kit (what `cargo xtask xash-kit` runs): every studio model in the valve
folder's models, into <cache folder>/mdl-lod.bin, each model's levels
cached by the SHA-256 of its files and these tools (so a kit made again
reads the models' stamps only, as tools/pvrtc/pack.py's --kit), the
parts made in parallel. Prints the file's path last.

Which parts: every body part model of 150 triangles or more, but not the
weapons in the hands (v_*.mdl: drawn at arm's length, never far). A level
is kept only when it sends fewer corners than the finer one before it
(the 2700G's words and the CPU's corners are what it saves).

Each level's meshes are new strips (greedy: each strip grown from the
triangle with the fewest free neighbours, as the textbook's SGI tstrip
does; R428's own levels are small enough that a longer search gains
under 2% of corners), in the game's own command form: a count (negative
for a fan), then vertex, normal, s, t a corner, ending with 0 (the
engine's mesh path reads them as it reads the stored ones).

The file (little endian): "RPMLOD1\\0", the count, 0; a 64-byte entry a
model sorted by name (name[48] "models/x.mdl" lower case, the header's
shape key u32 (`shape_key`), offset u32 from the file's start, bytes u32, 0 u32); then
each model's chunk: nsub u16, 0 u16; per part: the part's model record's
offset in the .mdl u32, nmesh u16, nlevels u16, radius f32 (the
farthest vertex from the model's origin over its sampled poses, x 1.25
and 8 more: the pick measures depth to the model's nearest point), then
per level error f32
(model units) and nmesh u32 offsets (from the chunk's start) of its
streams, finest first; then the streams (int16).
"""

import glob
import hashlib
import json
import os
import pickle
import struct
import sys
from multiprocessing import Pool


sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import mdl  # noqa: E402
from parts import MIN_TRIS, _part, check_strips, parts_of, strips  # noqa: E402,F401

ENTRY = struct.calcsize('<48sIIII')
assert ENTRY == 64
# what decides a part's levels (pack.py only lays them out: not in the key)
TOOLS = ('mdl.py', 'simplify.py', 'parts.py')


def _stream(cmds):
    w = []
    for fan, c in cmds:
        w.append(-len(c) if fan else len(c))
        for corner in c:
            w.extend(corner)
    w.append(0)
    return struct.pack('<%dh' % len(w), *w)


def chunk(path, parts):
    """The model's chunk: parts [(model record offset, nmesh, levels)]."""
    head = 4 + sum(12 + len(lv) * (4 + 4 * nm) for _o, nm, _r, lv in parts)
    meta, data = [struct.pack('<HH', len(parts), 0)], []
    at = head
    for off, nm, radius, lv in parts:
        meta.append(struct.pack('<IHHf', off, nm, len(lv), radius))
        for err, cmds in lv:
            meta.append(struct.pack('<f', err))
            for c in cmds:
                s = _stream(c)
                meta.append(struct.pack('<I', at))
                data.append(s)
                at += len(s)
    out = b''.join(meta) + b''.join(data)
    assert len(b''.join(meta)) == head
    return out


def shape_key(path):
    """The model's identity the game checks before it uses the levels: FNV-1a
    (32 bits) over the header's bytes 140-180 (bones, controllers, hit
    boxes, sequences and sequence groups: counts and offsets) and 204-212
    (body parts). Not the header's length: the X51v's low-memory engine
    cuts the texture data and rewrites the length (mod_studio.c,
    Mod_MaybeTruncateStudioTextureData), as it does when it joins a t.mdl;
    these fields neither touches. ref_rp's RP_LodShapeKey is the same."""
    with open(path, 'rb') as f:
        h = f.read(212)
    if len(h) < 212:
        raise ValueError('%s: header cut short' % path)
    k = 0x811C9DC5
    for byte in h[140:180] + h[204:212]:
        k = ((k ^ byte) * 0x01000193) & 0xFFFFFFFF
    return k


def _sha(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for block in iter(lambda: f.read(1 << 20), b''):
            h.update(block)
    return h.hexdigest()


def kit(valve, cache):
    os.makedirs(cache, exist_ok=True)
    here = os.path.dirname(os.path.abspath(__file__))
    tools = hashlib.sha256(b''.join(_sha(os.path.join(here, t)).encode() for t in TOOLS)).hexdigest()
    stamps_path = os.path.join(cache, 'stamps.json')
    try:
        with open(stamps_path, encoding='utf-8') as f:
            stamps = json.load(f)
    except (OSError, ValueError):
        stamps = {}
    models = [p for p in mdl.find_models(valve) if not os.path.basename(p).lower().startswith('v_')]
    if not models:
        sys.exit('pack.py --kit: %s has no models: not the game folder (is the card there?)' % valve)
    fresh, keys, hashed = {}, {}, 0
    for p in models:
        files = [p] + ([p[:-4] + 't.mdl'] if os.path.exists(p[:-4] + 't.mdl') else [])
        h = hashlib.sha256(tools.encode())
        for f in files:
            rel = os.path.relpath(f, valve).replace(os.sep, '/').lower()
            st = os.stat(f)
            old = stamps.get(rel)
            if old and old[0] == st.st_size and old[1] == st.st_mtime_ns:
                sha = old[2]
            else:
                sha = _sha(f)
                hashed += 1
            fresh[rel] = [st.st_size, st.st_mtime_ns, sha]
            h.update(sha.encode())
        keys[p] = h.hexdigest()[:20]
    if fresh != stamps:
        with open(stamps_path, 'w', encoding='utf-8', newline='\n') as f:
            json.dump(fresh, f, indent=0, sort_keys=True)
    jobs, have = [], {}
    for p in models:
        cpath = os.path.join(cache, 'parts', '%s-%s.pkl' % (os.path.basename(p)[:-4].lower(), keys[p]))
        if os.path.exists(cpath):
            with open(cpath, 'rb') as f:
                have[p] = pickle.load(f)
            continue
        try:
            ps = list(parts_of(p))
        except (ValueError, OSError) as e:
            print('skipped %s: %s' % (os.path.basename(p), e), flush=True)
            have[p] = []
            continue
        have[p] = None
        jobs += [(p, bi, mi) for bi, mi, _m in ps]
        if not ps:
            have[p] = []
    print('mdl-lod.bin: %d models (%d hashed again), %d parts to make' % (len(models), hashed, len(jobs)), flush=True)
    made = {}
    if jobs:
        with Pool() as pool:
            for job, (radius, lv) in pool.imap_unordered(_part, jobs):
                made[job] = (radius, lv)
                print('  %s part %d/%d: %s' % (os.path.basename(job[0]), job[1], job[2],
                                               ', '.join('%.2f' % e for e, _c in lv) or 'no level'), flush=True)
    os.makedirs(os.path.join(cache, 'parts'), exist_ok=True)
    for p in models:
        if have[p] is None:
            rows = []
            s = mdl.Studio(p)
            for bi, mi, m in parts_of(p):
                radius, lv = made[(p, bi, mi)]
                if lv:
                    rows.append((s.model_offset(bi, mi), len(m.meshes), radius, lv))
            have[p] = rows
            cpath = os.path.join(cache, 'parts', '%s-%s.pkl' % (os.path.basename(p)[:-4].lower(), keys[p]))
            with open(cpath + '.part', 'wb') as f:
                pickle.dump(rows, f)
            os.replace(cpath + '.part', cpath)
    entries = []
    for p in models:
        if have[p]:
            name = 'models/' + os.path.basename(p).lower()
            entries.append((name, shape_key(p), chunk(p, have[p])))
    entries.sort()
    out = os.path.join(cache, 'mdl-lod.bin')
    head = 16 + ENTRY * len(entries)
    idx, data, at = [], [], head
    for name, key, c in entries:
        idx.append(struct.pack('<48sIIII', name.encode('latin1').ljust(48, b'\0'), key, at, len(c), 0))
        data.append(c)
        at += len(c)
    with open(out + '.part', 'wb') as f:
        f.write(b'RPMLOD1\0' + struct.pack('<II', len(entries), 0))
        f.write(b''.join(idx))
        f.write(b''.join(data))
    os.replace(out + '.part', out)
    print('%s: %d models, %d KiB' % (out, len(entries), at >> 10), flush=True)
    print(out)


def main():
    if sys.argv[1:2] == ['--selftest']:
        import selftest
        selftest.run()
        return
    if sys.argv[1:2] != ['--kit']:
        sys.exit(__doc__)
    import selftest
    selftest.run()
    kit(*sys.argv[2:4])


if __name__ == '__main__':
    main()
