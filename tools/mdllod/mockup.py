"""R428's mock-ups: a model's detail levels beside the full model, at the
distances a fight shows it, each level the one the device's rule picks
(the coarsest whose measured error is under half a game pixel at that
distance), drawn at the X51v's pixel size and enlarged with whole pixels,
and their difference x8. Usage:

python tools/mdllod/mockup.py <valve folder> <model name> <out.png> [cache folder]

The levels are cached (keyed by the model's bytes and these tools') in
the cache folder, target/mdllod by default.
"""

import hashlib
import os
import pickle
import sys

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import mdl  # noqa: E402
import render  # noqa: E402
import simplify  # noqa: E402

FEET = (25, 50, 100, 200)
PIXEL = 0.5             # the rule: the outline moves under half a pixel
SHOW_H = 300            # the enlarged soldier's height on the sheet


def _key(path):
    h = hashlib.sha256()
    here = os.path.dirname(os.path.abspath(__file__))
    for f in ('mdl.py', 'simplify.py', 'mockup.py'):
        h.update(open(os.path.join(here, f), 'rb').read())
    h.update(open(path, 'rb').read())
    tpath = path[:-4] + 't.mdl'
    if os.path.exists(tpath):
        h.update(open(tpath, 'rb').read())
    return h.hexdigest()[:16]


def model_levels(studio, cache):
    """Each body part's first model and its levels: [(model, original
    triangles, [Level])], cached."""
    os.makedirs(cache, exist_ok=True)
    path = os.path.join(cache, '%s-%s.pkl' % (os.path.basename(studio.path)[:-4], _key(studio.path)))
    if os.path.exists(path):
        with open(path, 'rb') as f:
            return pickle.load(f)
    poses = simplify.poses_of(studio)
    out = []
    for bp in studio.bodyparts:
        m = bp['models'][0]
        if not len(m.verts):
            continue
        orig, lv, _locked = simplify.levels(studio, m, poses=poses)
        print('  %s: %d triangles; levels %s' % (m.name, len(orig), ', '.join(
            '%d at %.2f' % (len(x.tris), x.error) for x in lv)), flush=True)
        out.append((bp['name'], orig, [(x.tris, x.error, x.geo, x.tex) for x in lv]))
    with open(path + '.part', 'wb') as f:
        pickle.dump(out, f)
    os.replace(path + '.part', path)
    return out


def pick(levels, dist):
    """The device's rule: the coarsest level whose error, in pixels at
    this distance, is under PIXEL."""
    px = render.FOCAL / dist
    best = None
    for tris, err, _g, _t in levels:
        if err * px < PIXEL:
            best = (tris, err)
    return best


def sheet(valve, name, out, cache):
    studio = mdl.Studio(os.path.join(valve, 'models', name + '.mdl'))
    lv = model_levels(studio, cache)
    models = {bp['name']: bp['models'][0] for bp in studio.bodyparts}
    seq = next((k for k, s in enumerate(studio.seqs) if s['label'].startswith('run') and s['group'] == 0), 0)
    mats = studio.pose(seq, studio.seqs[seq]['frames'] // 2)
    rows = []
    total = sum(len(o) for _n, o, _l in lv)
    for ft in FEET:
        dist = ft * 12.0            # a Half-Life unit is an inch
        full_parts, lod_parts, sent = [], [], 0
        for bname, orig, levels in lv:
            full_parts.append((models[bname], orig))
            p = pick(levels, dist)
            tris = p[0] if p else orig
            lod_parts.append((models[bname], tris))
            sent += len(tris)
        a = render.frame(studio, full_parts, mats, dist)
        b = render.frame(studio, lod_parts, mats, dist)
        bg = np.array(render.BACKGROUND, np.uint8)
        mask = (a != bg).any(-1) | (b != bg).any(-1)
        ys, xs = np.nonzero(mask)
        y0, y1, x0, x1 = ys.min() - 3, ys.max() + 4, xs.min() - 3, xs.max() + 4
        diff = np.abs(a.astype(int) - b.astype(int))
        changed = int((diff.max(-1) > 0).sum())
        shown = int(mask.sum())
        zoom = max(1, SHOW_H // (y1 - y0))
        crops = [a[y0:y1, x0:x1], b[y0:y1, x0:x1], np.clip(diff[y0:y1, x0:x1] * 8, 0, 255).astype(np.uint8)]
        crops = [Image.fromarray(c).resize((c.shape[1] * zoom, c.shape[0] * zoom), Image.NEAREST) for c in crops]
        rows.append((ft, sent, changed, shown, int(diff.max()), zoom, crops))
    gap, head = 16, 64
    cw = max(sum(c.size[0] for c in r[6]) + 2 * gap for r in rows)
    width = max(cw, 900) + 2 * gap
    height = 70 + sum(max(c.size[1] for c in r[6]) + head for r in rows) + gap
    img = Image.new('RGB', (width, height), (24, 26, 30))
    d = ImageDraw.Draw(img)
    d.text((gap, 12), '%s (%s): full model (left), the level the device picks (middle), their difference x8 (right)' % (
        name, studio.seqs[seq]['label']), fill=(235, 235, 235))
    d.text((gap, 32), 'Each at the X51v\'s own pixels (640 x 480 game picture), enlarged with whole pixels. '
           'Rule: the coarsest level whose error is under %.1f pixel.' % PIXEL, fill=(180, 180, 180))
    y = 70
    for ft, sent, changed, shown, dmax, zoom, crops in rows:
        d.text((gap, y + 8), '%d ft (%d units): %d of %d triangles sent (%d%% fewer); %d of %d model pixels differ '
               '(largest %d of 255); enlarged x%d' % (ft, ft * 12, sent, total, round(100 * (total - sent) / total),
                                                      changed, shown, dmax, zoom), fill=(235, 235, 235))
        x = gap
        for c in crops:
            img.paste(c, (x, y + head - 20))
            x += c.size[0] + gap
        y += max(c.size[1] for c in crops) + head
    img.save(out)
    for ft, sent, changed, shown, dmax, zoom, _c in rows:
        print('%d ft: %d of %d triangles, %d of %d pixels differ, largest %d' % (ft, sent, total, changed, shown, dmax))
    print(out)


def main():
    valve, name, out = sys.argv[1:4]
    cache = sys.argv[4] if len(sys.argv) > 4 else os.path.join('target', 'mdllod')
    sheet(valve, name, out, cache)


if __name__ == '__main__':
    main()
