"""R428: one model part's detail levels, made on the PC (the slow part of
tools/mdllod/pack.py, run in parallel and cached): the part's levels from
simplify.py, each as new strips in the game's own command form, and the
radius the game's pick uses. The kit's cache of parts is keyed by the
hashes of this file, mdl.py and simplify.py (what decides a part's
levels), not of pack.py, which only lays the parts out in the card file.
"""

import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import mdl  # noqa: E402
import simplify  # noqa: E402

MIN_TRIS = 150


def _wind(t):
    """The triangle's three rotations (same winding)."""
    return {t, (t[1], t[2], t[0]), (t[2], t[0], t[1])}


def strips(tris):
    """[(fan, [corner])] covering the triangles (corners (v, n, s, t)),
    each command's triangles in the engine's strip order."""
    left = {i: t for i, t in enumerate(tris)}
    by_edge = {}
    for i, t in left.items():
        for a, b in ((0, 1), (1, 2), (2, 0)):
            by_edge.setdefault((t[a], t[b]), []).append(i)

    def free_neighbours(i):
        t = left[i]
        n = 0
        for a, b in ((0, 1), (1, 2), (2, 0)):
            n += sum(1 for j in by_edge.get((t[b], t[a]), ()) if j in left and j != i)
        return n

    out = []
    while left:
        start = min(left, key=lambda i: (free_neighbours(i), i))
        best = None
        for rot in sorted(_wind(left[start])):
            s = list(rot)
            used = {start}
            while True:
                k = len(s)
                # triangle k-2 of the strip: even k (a, b, x), odd (b, a, x)
                a, b = s[k - 2], s[k - 1]
                found = None
                for j in by_edge.get((b, a), []) + by_edge.get((a, b), []):
                    if j in used or j not in left:
                        continue
                    t = left[j]
                    x = [c for c in t if c not in (a, b)]
                    if len(x) != 1:
                        continue
                    want = (a, b, x[0]) if k % 2 == 0 else (b, a, x[0])
                    if want in _wind(t):
                        found = (j, x[0])
                        break
                if not found:
                    break
                used.add(found[0])
                s.append(found[1])
            if best is None or len(s) > len(best[0]):
                best = (s, used)
        for j in best[1]:
            del left[j]
        out.append((False, best[0]))
    return out


def check_strips(cmds, tris):
    """The commands draw exactly the triangles (as sets, winding kept)."""
    got = set()
    for fan, c in cmds:
        m = mdl.Mesh(0, [(fan, c)])
        for t in m.triangles():
            got.add(min(_wind(t)))
    return got == {min(_wind(t)) for t in tris}


def _part(job):
    """One part's levels as [(error, [mesh streams])], for the cache."""
    path, bi, mi = job
    studio = mdl.Studio(path)
    model = studio.bodyparts[bi]['models'][mi]
    poses = simplify.poses_of(studio)
    orig, lv, _locked = simplify.levels(studio, model, poses=poses)
    reach = max(float(np.linalg.norm(mdl.posed(model, m), axis=1).max()) for m in poses + [studio.pose(0, 0)])
    radius = reach * 1.25 + 8.0
    nmesh = len(model.meshes)
    corners = sum(len(c) for me in model.meshes for _f, c in me.cmds)
    out = []
    for level in lv:
        by_mesh = [[] for _ in range(nmesh)]
        for m, t in level.tris:
            by_mesh[m].append(t)
        cmds = [strips(ts) for ts in by_mesh]
        for c, ts in zip(cmds, by_mesh):
            assert check_strips(c, ts), (path, model.name)
        n = sum(len(cc) for c in cmds for _f, cc in c)
        if n >= corners:
            continue
        corners = n
        out.append((level.error, cmds))
    return job, (radius, out)


def parts_of(path):
    s = mdl.Studio(path)
    for bi, bp in enumerate(s.bodyparts):
        for mi, m in enumerate(bp['models']):
            if sum(len(me.triangles()) for me in m.meshes) >= MIN_TRIS:
                yield bi, mi, m
