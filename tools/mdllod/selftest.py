"""R428: the detail-level tools' guard tests, on made-up models (no game
files): `python tools/mdllod/pack.py --selftest`, which the kit runs
before it packs. Each test names the mistake it catches.
"""

import numpy as np

import mdl
import pack
import parts
import simplify


def _grid(n, bones=1, wave=0.0):
    """An n x n grid of squares in the plane z = 0 (or a gentle wave), one
    mesh, its texture laid flat (s, t = x, y in texels), two triangles a
    square, as strips of one triangle each; with `bones` 2, the left half's
    vertices on bone 0 and the right half's on bone 1."""
    verts, vbone = [], []
    for y in range(n + 1):
        for x in range(n + 1):
            verts.append((x * 4.0, y * 4.0, wave * np.sin(x * 0.7) * np.cos(y * 0.5)))
            vbone.append(0 if bones == 1 or x <= n // 2 else 1)
    cmds = []

    def c(x, y):
        return (y * (n + 1) + x, 0, x * 8, y * 8)
    for y in range(n):
        for x in range(n):
            cmds.append((False, [c(x, y), c(x + 1, y), c(x, y + 1)]))
            cmds.append((False, [c(x + 1, y), c(x + 1, y + 1), c(x, y + 1)]))
    model = mdl.Model('grid', np.array(verts), np.array(vbone), np.array([(0.0, 0.0, 1.0)]),
                      np.array([0]), [mdl.Mesh(0, cmds)])
    mats = np.zeros((2, 3, 4))
    mats[:, :, :3] = np.eye(3)
    return model, mats


def test_a_flat_grid_simplifies_without_error():
    """Catches a simplifier that cuts nothing, or that moves the surface
    or the texture where no move is needed (a flat, evenly textured grid
    loses most triangles at no error)."""
    model, mats = _grid(6)
    orig, steps, locked, pts, _ = simplify.simplify(model, [mats])
    assert len(orig) == 72
    free = [s for s in steps if s[0] < 1e-6]
    assert len(free[-1][1]) <= 36, len(free[-1][1])
    snaps = simplify.simplify(model, [mats], {len(free)})[4]
    e, g, t = simplify.measure(model, pts, snaps[len(free)], free[-1][1], [mats])
    assert e < 1e-6, (e, g, t)


def test_the_original_measures_no_error():
    """Catches a measure that reports error where there is none."""
    model, mats = _grid(4, wave=2.0)
    orig, steps, locked, pts, snaps = simplify.simplify(model, [mats], {1})
    first = {p: orig[pts.tri[p]][1] if pts.tri[p] >= 0 else None for p in range(len(pts.vert))}
    # every corner point on a triangle holding its vertex
    own = {}
    for p, t in first.items():
        if t is None:
            v = pts.vert[p]
            t = next(tt for _m, tt in orig if any(c[0] == v and (c[2], c[3]) == tuple(pts.uv[p]) for c in tt))
        own[p] = t
    e, g, t = simplify.measure(model, pts, own, orig, [mats])
    assert e < 1e-9, (e, g, t)


def test_no_collapse_crosses_a_bone():
    """Catches a collapse between vertices of two bones (the part would
    stretch at every pose but the one it was made in)."""
    model, mats = _grid(6, bones=2)
    _orig, steps, _locked, _pts, _ = simplify.simplify(model, [mats])
    assert steps
    for _e, _t, u, v in steps:
        assert model.vbone[u] == model.vbone[v], (u, v)


def test_a_curved_grid_s_error_grows_and_is_measured():
    """Catches a tracked error that falls as more is cut, or a level whose
    measured error is under what its steps tracked (the measure missing a
    move)."""
    model, mats = _grid(6, wave=3.0)
    orig, steps, _locked, pts, _ = simplify.simplify(model, [mats])
    errs = [s[0] for s in steps]
    assert all(b >= a for a, b in zip(errs, errs[1:]))
    k = len(steps) // 2
    snaps = simplify.simplify(model, [mats], {k})[4]
    e, _g, _t = simplify.measure(model, pts, snaps[k], steps[k - 1][1], [mats])
    assert e >= errs[k - 1] - 1e-6, (e, errs[k - 1])


def test_strips_draw_exactly_the_triangles():
    """Catches strips that drop, add or turn a triangle (a hole or a face
    seen from behind on the X51v)."""
    model, _mats = _grid(5)
    tris = [t for _m, t in simplify._corners(model)]
    rng = np.random.default_rng(7)
    keep = [t for t in tris if rng.random() < 0.7]
    for case in (tris, keep, tris[:1]):
        cmds = parts.strips(case)
        assert parts.check_strips(cmds, case)
        assert sum(len(c) for _f, c in cmds) <= 3 * len(case)
    # a whole grid strips into long runs: far fewer corners than 3 each
    assert sum(len(c) for _f, c in parts.strips(tris)) < 2 * len(tris)


def test_the_chunk_is_laid_out_as_the_game_reads_it():
    """Catches a chunk whose offsets miss their streams."""
    model, mats = _grid(3)
    tris = [t for _m, t in simplify._corners(model)]
    cmds = parts.strips(tris[:6])
    c = pack.chunk('x', [(1234, 1, 50.0, [(0.5, [cmds])])])
    import struct
    nsub, = struct.unpack_from('<H', c, 0)
    off, nm, nl, radius = struct.unpack_from('<IHHf', c, 4)
    err, at = struct.unpack_from('<fI', c, 16)
    assert (nsub, off, nm, nl, radius, err) == (1, 1234, 1, 1, 50.0, 0.5)
    n, = struct.unpack_from('<h', c, at)
    assert n == len(cmds[0][1])
    assert struct.unpack_from('<4h', c, at + 2) == tuple(cmds[0][1][0])


def test_the_shape_key_ignores_what_the_engine_rewrites():
    """Catches a model identity the X51v's engine changes as it loads (its
    low-memory build rewrites the length and the texture fields, so every
    model was 'not the one measured' in the first emulator fight), or one
    blind to a different model (another bone count)."""
    import os
    import struct
    import tempfile
    head = bytearray(range(212))

    def key_of(h):
        with tempfile.NamedTemporaryFile(suffix='.mdl', delete=False) as f:
            f.write(bytes(h))
        try:
            return pack.shape_key(f.name)
        finally:
            os.unlink(f.name)
    k = key_of(head)
    loaded = bytearray(head)
    struct.pack_into('<i', loaded, 72, 12345)            # length
    struct.pack_into('<3i', loaded, 180, 0, 999, 999)    # textures: count, index, data index
    assert key_of(loaded) == k
    other = bytearray(head)
    struct.pack_into('<i', other, 140, 77)               # another bone count
    assert key_of(other) != k


def run():
    tests = [v for k, v in sorted(globals().items()) if k.startswith('test_')]
    for t in tests:
        t()
    print('tools/mdllod self-test: %d passed' % len(tests), flush=True)
