"""R428: a small software renderer for the detail-level mock-ups: a
studio model posed and drawn into the game's 640 x 480 picture as the
X51v draws it (a 90 degree view across, one texel a sample from the skin
atlas, the light per vertex Gouraud shaded and multiplied into the
texel, no smoothing of edges), so the full model and a level can be laid
side by side at the pixel size the device shows them.
"""

import numpy as np

import mdl

W, H = 640, 480
FOCAL = W / 2           # 90 degrees across
BACKGROUND = (64, 72, 80)


def camera(dist, yaw_deg, eye=64.0, aim=36.0):
    """A camera `dist` units from the model's feet, at eye height, looking
    at its middle; yaw 0 sees its face (studio models face +x)."""
    y = np.radians(yaw_deg)
    pos = np.array([dist * np.cos(y), dist * np.sin(y), eye])
    f = np.array([0.0, 0.0, aim]) - pos
    f /= np.linalg.norm(f)
    r = np.cross(f, [0.0, 0.0, 1.0])
    r /= np.linalg.norm(r)
    u = np.cross(r, f)
    return pos, f, r, u


def draw(studio, parts, mats, cam, img=None, zbuf=None):
    """Draws [(model, triangles)] at the pose `mats` into img (H, W, 3)."""
    if img is None:
        img = np.empty((H, W, 3), np.float64)
        img[:] = BACKGROUND
        zbuf = np.full((H, W), np.inf)
    pos, f, r, u = cam
    light = np.array([-0.4, -0.3, -0.85])
    light /= np.linalg.norm(light)
    for model, tris in parts:
        if not tris:
            continue
        v = mdl.posed(model, mats) - pos
        z = v @ f
        sx = W / 2 + (v @ r) / np.maximum(z, 1e-3) * FOCAL
        sy = H / 2 - (v @ u) / np.maximum(z, 1e-3) * FOCAL
        n = mdl.posed(model, mats, 'norms')
        n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-9)
        lit = 0.55 + 0.45 * np.clip((-(n @ light) + 0.5) / 1.5, 0, 1)
        for mi, t in tris:
            tex = studio.textures[studio.skins[0][model.meshes[mi].skinref]]
            vi = [c[0] for c in t]
            if min(z[vi]) < 1:
                continue
            x, y = sx[vi], sy[vi]
            area = (x[1] - x[0]) * (y[2] - y[0]) - (x[2] - x[0]) * (y[1] - y[0])
            if area >= 0:           # facing away (clockwise on the screen here)
                continue
            x0, x1 = max(int(np.floor(x.min())), 0), min(int(np.ceil(x.max())), W - 1)
            y0, y1 = max(int(np.floor(y.min())), 0), min(int(np.ceil(y.max())), H - 1)
            if x0 > x1 or y0 > y1:
                continue
            gx, gy = np.meshgrid(np.arange(x0, x1 + 1) + 0.5, np.arange(y0, y1 + 1) + 0.5)
            w0 = ((x[1] - gx) * (y[2] - gy) - (x[2] - gx) * (y[1] - gy)) / area
            w1 = ((x[2] - gx) * (y[0] - gy) - (x[0] - gx) * (y[2] - gy)) / area
            w2 = 1 - w0 - w1
            inside = (w0 >= 0) & (w1 >= 0) & (w2 >= 0)
            if not inside.any():
                continue
            iz = w0 / z[vi[0]] + w1 / z[vi[1]] + w2 / z[vi[2]]
            depth = 1 / iz
            ys, xs = np.nonzero(inside)
            ys, xs = ys + y0, xs + x0
            d = depth[inside]
            nearer = d < zbuf[ys, xs]
            if not nearer.any():
                continue
            ys, xs, d = ys[nearer], xs[nearer], d[nearer]
            a = np.stack([w0, w1, w2], -1)[inside][nearer]
            # perspective-correct texture place and light
            pz = a / z[vi] * d[:, None]
            s = pz @ np.array([c[2] for c in t], float)
            tt = pz @ np.array([c[3] for c in t], float)
            li = pz @ lit[[c[1] for c in t]]
            tx = np.clip(np.floor(s).astype(int), 0, tex['w'] - 1)
            ty = np.clip(np.floor(tt).astype(int), 0, tex['h'] - 1)
            img[ys, xs] = tex['rgb'][ty, tx] * li[:, None]
            zbuf[ys, xs] = d
    return img, zbuf


def frame(studio, parts, mats, dist, yaw=30.0):
    img, _ = draw(studio, parts, mats, camera(dist, yaw))
    return np.clip(img, 0, 255).astype(np.uint8)
