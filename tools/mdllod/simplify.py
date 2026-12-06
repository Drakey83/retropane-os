"""R428: detail levels for one studio model, made on the PC.

Rule 0 (docs/research/sheets/r428-model-detail-levels.md): GoldSrc draws
one mesh at every distance; Source's textbook way is an artist's levels
switched at hand-tuned distances (a pop at each); the textbook simplifier
orders collapses by quadric error (Garland-Heckbert 1997) and locks the
texture seams. Ours:

- half-edge collapses (u onto v: no new vertices), so a level is only a
  new list of corners over the model's own vertices and normals: the
  card file holds index lists, the CPU's bone and lighting work can skip
  the vertices a level leaves out, and animation stays exact;
- a collapse only between vertices bound to the same bone (a rigid part:
  no stretching at any pose), never on a part's open outline (the joins
  between parts can't crack), never flipping a face, never breaking the
  surface's manifold (the link condition);
- seams and hard creases are not locked: a vertex's corners fall into
  wedges (Hoppe 1996: the triangles around it sharing one texture place
  and normal), and a vertex of two wedges may slide along the seam edge
  between them, each wedge taking v's corner from its own side (the
  grunt's gun is creases everywhere: locked, it could lose nothing);
- ordered by the error each collapse measures, not a quadric's guess:
  every original corner and triangle centre is tracked on a live
  triangle of its own wedge (as Hoppe's progressive meshes keep their
  points), and a collapse costs the largest error of the points it
  moves, their distance and their texture's shift (in model units
  through the local texel size). The quadric knows nothing of the skin:
  on the grunt's body its first collapse already shifts the texture 0.6
  units;
- each level then measured over poses from every sequence through the
  same tracked points (each point to its own triangle: a nearest-surface
  match picks the wrong part where parts lie close, the arm against the
  body) and two-sided (the level's surface to the original's nearest),
  so a level that looks right standing but wrong mid-run can't pass.

The device picks per frame the coarsest level whose error is under half
a pixel at the model's depth.
"""

import heapq
from collections import defaultdict

import numpy as np

import mdl


class Level:
    def __init__(self, tris, error, geo, tex, step):
        self.tris = tris        # [(mesh, (corner, corner, corner))], corner = (v, n, s, t)
        self.error = error      # model units, the larger of the two below
        self.geo = geo
        self.tex = tex
        self.step = step


def _corners(model):
    tris = []
    for mi, mesh in enumerate(model.meshes):
        for t in mesh.triangles():
            if t[0][0] == t[1][0] or t[1][0] == t[2][0] or t[0][0] == t[2][0]:
                continue
            tris.append((mi, t))
    return tris


def poses_of(studio, most=12):
    """Poses sampled from every sequence in the model file (each one's
    first, middle and last frame), spread evenly to at most `most`."""
    out = []
    for k, s in enumerate(studio.seqs):
        if s['group'] != 0:
            continue
        for f in sorted({0, s['frames'] // 2, max(s['frames'] - 1, 0)}):
            out.append((k, f))
    if len(out) > most:
        idx = np.linspace(0, len(out) - 1, most).round().astype(int)
        out = [out[i] for i in sorted(set(idx))]
    return [studio.pose(k, f) for k, f in out]


def _tri_scale(p, st):
    """Model units a texel on a triangle (corner positions, s/t)."""
    area = np.linalg.norm(np.cross(p[1] - p[0], p[2] - p[0])) * 0.5
    uva = abs((st[1][0] - st[0][0]) * (st[2][1] - st[0][1]) - (st[2][0] - st[0][0]) * (st[1][1] - st[0][1])) * 0.5
    if uva < 1e-6 or area < 1e-9:
        return 0.0
    return (area / uva) ** 0.5


class Points:
    """The tracked points: each original corner (once per mesh, place and
    normal) and each original triangle's centre, with its texture place
    and the model units a texel there."""

    def __init__(self, pos, tris):
        self.vert, self.tri, self.uv, self.scale = [], [], [], []
        self.first = []             # original triangle -> its points
        seen = {}
        for i, (mi, t) in enumerate(tris):
            p = pos[[c[0] for c in t]]
            k = _tri_scale(p, [(c[2], c[3]) for c in t])
            mine = []
            for c in t:
                if (mi, c) not in seen:
                    seen[(mi, c)] = len(self.vert)
                    self.vert.append(c[0])
                    self.tri.append(-1)
                    self.uv.append((c[2], c[3]))
                    self.scale.append(k)
                    mine.append(seen[(mi, c)])
            self.vert.append(-1)
            self.tri.append(i)
            self.uv.append((sum(c[2] for c in t) / 3, sum(c[3] for c in t) / 3))
            self.scale.append(k)
            mine.append(len(self.vert) - 1)
            self.first.append(mine)
        self.vert = np.array(self.vert)
        self.tri = np.array(self.tri)
        self.uv = np.array(self.uv, float)
        self.scale = np.array(self.scale)
        self.orig = tris

    def at(self, pos, ids=None):
        ids = np.arange(len(self.vert)) if ids is None else np.asarray(ids)
        out = np.empty((len(ids), 3))
        v = self.vert[ids]
        isv = v >= 0
        out[isv] = pos[v[isv]]
        for k in np.nonzero(~isv)[0]:
            t = self.orig[self.tri[ids[k]]][1]
            out[k] = (pos[t[0][0]] + pos[t[1][0]] + pos[t[2][0]]) / 3
        return out


def _err(P, uv, scale, tris, pos, pair=False):
    """Distances and texture shifts (model units) of points P on triangles:
    each point on its own triangle (pair) or on every triangle."""
    A, B, C = (np.array([pos[t[k][0]] for t in tris]) for k in range(3))
    d, bary = _closest(P, A, B, C, pair)
    tuv = np.array([[[c[2], c[3]] for c in t] for t in tris], float)
    if pair:
        got = np.einsum('mk,mkj->mj', bary, tuv)
        shift = np.linalg.norm(got - uv, axis=1) * scale
    else:
        got = np.einsum('mnk,nkj->mnj', bary, tuv)
        shift = np.linalg.norm(got - uv[:, None, :], axis=2) * scale[:, None]
    return d, shift


def simplify(model, cost_poses, snap=()):
    """The model's collapse order, each step chosen by its measured error,
    the largest over `cost_poses` (the first places the points): a joint's
    triangles bend with the pose, so a collapse that holds standing can
    fail mid-run (the grunt's body: 270 triangles at 2 units standing,
    440 once 12 poses are checked).
    Returns the original triangles, the steps [(error so far, triangles
    after)], the locked vertices, the tracked points and, for each step
    in `snap`, the points' triangles then ({point: triangle corners}).
    Each step is (error so far, triangles after, u, v: u collapsed onto v)."""
    allpos = [mdl.posed(model, m) for m in cost_poses]
    pos = allpos[0]
    tris = _corners(model)
    nv = len(model.verts)
    edges = defaultdict(int)
    for mi, t in tris:
        for a, b in ((0, 1), (1, 2), (2, 0)):
            edges[tuple(sorted((t[a][0], t[b][0])))] += 1
    locked = np.zeros(nv, bool)
    for (a, b), n in edges.items():
        if n != 2:
            locked[a] = locked[b] = True
    pts = Points(pos, tris)
    live = list(tris)
    vtris = defaultdict(set)
    owned = defaultdict(list)
    for i, (mi, t) in enumerate(live):
        for c in t:
            vtris[c[0]].add(i)
        owned[i] = list(pts.first[i])
    gen = np.zeros(nv, int)
    heap = []

    def corner(i, v):
        mi, t = live[i]
        for c in t:
            if c[0] == v:
                return (mi,) + tuple(c)

    def wedges(u):
        w = defaultdict(set)
        for i in vtris[u]:
            c = corner(i, u)
            w[(c[0],) + c[2:]].add(i)
        return w

    def neighbours(v):
        s = set()
        for i in vtris[v]:
            for c in live[i][1]:
                s.add(c[0])
        s.discard(v)
        return s

    def plan(u, v):
        """The collapse's new triangles and its error, or None."""
        shared = vtris[u] & vtris[v]
        if len(shared) != 2:
            return None
        opp = set()
        for i in shared:
            for cc in live[i][1]:
                if cc[0] not in (u, v):
                    opp.add(cc[0])
        if (neighbours(u) & neighbours(v)) != opp:
            return None
        ws = wedges(u)
        if len(ws) > 2:
            return None
        side = {}
        for key, group in ws.items():
            s = group & shared
            if not s:
                return None     # a wedge off the edge: its seam would tear
            side[key] = corner(next(iter(s)), v)[1:]
        if len(ws) == 2 and any(len(group & shared) != 1 for group in ws.values()):
            return None
        changed = []
        for key, group in ws.items():
            vc = side[key]
            for i in group - shared:
                mi, t = live[i]
                nt = tuple(vc if cc[0] == u else cc for cc in t)
                for q in allpos:
                    n0 = np.cross(q[t[1][0]] - q[t[0][0]], q[t[2][0]] - q[t[0][0]])
                    n1 = np.cross(q[nt[1][0]] - q[nt[0][0]], q[nt[2][0]] - q[nt[0][0]])
                    l0, l1 = np.linalg.norm(n0), np.linalg.norm(n1)
                    if l1 < 1e-9 or (n0 @ n1) < 0.2 * l0 * l1:
                        return None
                changed.append((i, (mi, nt), key))
        if not changed:
            return None
        moves = []
        worst = 0.0
        for key, group in ws.items():
            mine = [p for i in group for p in owned[i]]
            if not mine:
                continue
            cand = [(i, nt) for i, nt, k in changed if k == key] or [(i, nt) for i, nt, _k in changed]
            e = None
            for q in allpos:
                d, shift = _err(pts.at(q, mine), pts.uv[mine], pts.scale[mine], [nt[1] for _i, nt in cand], q)
                e = np.maximum(d, shift) if e is None else np.maximum(e, np.maximum(d, shift))
            j = e.argmin(1)
            worst = max(worst, float(e[np.arange(len(j)), j].max()))
            moves += [(p, cand[j[k]][0]) for k, p in enumerate(mine)]
        return shared, changed, moves, worst

    def push(u):
        if locked[u]:
            return
        for v in neighbours(u):
            if model.vbone[u] == model.vbone[v]:
                p = plan(u, v)
                if p is not None:
                    heapq.heappush(heap, (p[3], gen[u], u, v))

    for u in range(nv):
        if vtris[u]:
            push(u)
    steps, snaps = [], {}
    worst = 0.0
    while heap:
        _c, g, u, v = heapq.heappop(heap)
        if g != gen[u] or not vtris[u]:
            continue
        p = plan(u, v)
        if p is None:
            continue
        shared, changed, moves, err = p
        for i in vtris[u]:
            owned[i] = []
        for i in shared:
            for cc in live[i][1]:
                vtris[cc[0]].discard(i)
            live[i] = None
        for i, nt, _k in changed:
            live[i] = nt
            vtris[v].add(i)
        for pt, i in moves:
            owned[i].append(pt)
        vtris[u] = set()
        worst = max(worst, err)
        steps.append((worst, [x for x in live if x is not None], u, v))
        if len(steps) in snap:
            snaps[len(steps)] = {pt: live[i][1] for i, ps in owned.items() if live[i] is not None for pt in ps}
        touched = set()
        for w in neighbours(v) | {v}:
            touched |= neighbours(w) | {w}
        for w in touched:
            gen[w] += 1
        for w in touched:
            push(w)
    return tris, steps, locked, pts, snaps


# -- measuring ---------------------------------------------------------------

def _closest(P, A, B, C, pair=False):
    """Closest points of each P (m,3) on each triangle (n,3 corners), or on
    its own triangle (pair: A, B, C (m,3)): the distances and barycentrics.
    Ericson, Real-Time Collision Detection 5.1.5, in arrays."""
    if not pair:
        P = P[:, None, :]
    ab, ac, ap = B - A, C - A, P - A
    d1, d2 = (ab * ap).sum(-1), (ac * ap).sum(-1)
    bp = P - B
    d3, d4 = (ab * bp).sum(-1), (ac * bp).sum(-1)
    cp = P - C
    d5, d6 = (ab * cp).sum(-1), (ac * cp).sum(-1)
    va = d3 * d6 - d5 * d4
    vb = d5 * d2 - d1 * d6
    vc = d1 * d4 - d3 * d2
    bary = np.zeros(va.shape + (3,))
    denom = va + vb + vc
    with np.errstate(divide='ignore', invalid='ignore'):
        v = vb / denom
        w = vc / denom
        bary[..., 0], bary[..., 1], bary[..., 2] = 1 - v - w, v, w
        # edge regions, then corner regions (later wins)
        t = d1 / (d1 - d3)
        r = (vc <= 0) & (d1 >= 0) & (d3 <= 0)
        bary[r] = np.stack([1 - t[r], t[r], 0 * t[r]], -1)
        t = d2 / (d2 - d6)
        r = (vb <= 0) & (d2 >= 0) & (d6 <= 0)
        bary[r] = np.stack([1 - t[r], 0 * t[r], t[r]], -1)
        t = (d4 - d3) / ((d4 - d3) + (d5 - d6))
        r = (va <= 0) & ((d4 - d3) >= 0) & ((d5 - d6) >= 0)
        bary[r] = np.stack([0 * t[r], 1 - t[r], t[r]], -1)
    bary[(d1 <= 0) & (d2 <= 0)] = [1, 0, 0]
    bary[(d3 >= 0) & (d4 <= d3)] = [0, 1, 0]
    bary[(d6 >= 0) & (d5 <= d6)] = [0, 0, 1]
    bary = np.nan_to_num(bary)
    Q = bary[..., 0:1] * A + bary[..., 1:2] * B + bary[..., 2:3] * C
    return np.linalg.norm(P - Q, axis=-1), bary


def _samples(pos, tris, per=2):
    """Points on the surface: the corners and a barycentric grid inside
    each triangle."""
    g = np.array([(1 - a / per - b / per, a / per, b / per)
                  for a in range(per + 1) for b in range(per + 1 - a)])
    p = np.array([pos[[c[0] for c in t]] for _m, t in tris])     # (n, 3, 3)
    return np.einsum('gk,nkj->ngj', g, p).reshape(-1, 3)


def measure(model, pts, snap, level, poses):
    """The level's error against the original, in model units, the largest
    over the poses: each tracked point's distance and texture shift on
    its own triangle, and the level's surface to the original's nearest.
    Returns (error, distance part, texture part)."""
    ids = np.array(sorted(snap))
    own = [snap[i] for i in ids]
    geo = tex = 0.0
    for mats in poses:
        pos = mdl.posed(model, mats)
        d, shift = _err(pts.at(pos, ids), pts.uv[ids], pts.scale[ids], own, pos, pair=True)
        geo = max(geo, float(d.max()))
        tex = max(tex, float(shift.max()))
        A, B, C = (pos[[t[k][0] for _m, t in pts.orig]] for k in range(3))
        d, _ = _closest(_samples(pos, level), A, B, C)
        geo = max(geo, float(d.min(1).max()))
    return max(geo, tex), geo, tex


def levels(studio, model, targets=(0.25, 0.5, 1.0, 2.0, 4.0), poses=None):
    """The model's detail levels: for each target error (model units), the
    longest run of steps whose tracked error stays under it, measured over
    the poses (a level over its target there is cut back until it holds)."""
    poses = poses if poses is not None else poses_of(studio)
    # the cost on the standing pose and every checked pose (with a third
    # of them, the body's 2-unit level measured 408 triangles, not 308)
    ref = [studio.pose(0, 0)] + list(poses)
    _orig, steps, _locked, _pts, _ = simplify(model, ref)
    cuts = []
    for target in targets:
        a = 0
        while a < len(steps) and steps[a][0] <= target:
            a += 1
        cuts.append(a)
    # the cut-back candidates too: every step at or under each cut
    want = set(range(1, max(cuts, default=0) + 1))
    orig, steps, locked, pts, snaps = simplify(model, ref, want)
    out = []
    lo = 0
    for target, a in zip(targets, cuts):
        a = max(a, lo)
        e = g = t = 0.0
        while a > lo:
            e, g, t = measure(model, pts, snaps[a], steps[a - 1][1], poses)
            if e <= target:
                break
            a -= max(1, (a - lo) // 4)
        if a <= lo:
            continue
        out.append(Level(steps[a - 1][1], e, g, t, a))
        lo = a
    return orig, out, locked
