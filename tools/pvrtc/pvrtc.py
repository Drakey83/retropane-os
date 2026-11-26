"""PVRTC 4 bpp (PVRTC1, opaque) encoder and decoder for the 2700G's textures.

R425 (the owner's c2a5g tower climb: the texture pool emptied and refilled
every frame; PVRTC 4 bpp, proven on the X51v in run T13, holds four times
the textures of RGB565). Rule 0: the textbook encoder guesses each block's
two colours once (its min and max); ours refines both whole low-resolution
colour images by least squares over several passes (the modulation chosen
per texel, then the colours solved with conjugate gradients through the
format's own bilinear upscale, wrapped as the texture tiles), so each texel
lands as close to the original as the format allows. Pure numpy, no
download.

The format (one 64-bit block a 4 x 4 texel cell): the modulation word, 2
bits a texel (texel (x, y) at bits 2 * (4 * y + x)); the colour word, bit 0
the mode (0 here: weights 0, 3/8, 5/8, 1), colour A in bits 1-15 (bit 15
set: opaque R5 G5 B4), colour B in bits 16-31 (bit 31 set: opaque R5 G5 B5).
A texel's two colours are each the bilinear blend of the four nearest
blocks' (block centres between texels 1 and 2), wrapping round the texture.
"""

import numpy as np

WEIGHTS = np.array([0.0, 3 / 8, 5 / 8, 1.0])


def _expand(c, bits):
    """A quantised channel to 0..255 (bit replication)."""
    c = c.astype(np.float64)
    if bits == 5:
        return np.floor(c * 8 + c / 4)
    return np.floor(c * 16 + c)  # 4 bits


def _quant(v, bits):
    m = (1 << bits) - 1
    return np.clip(np.round(v / 255.0 * m), 0, m).astype(np.int64)


def upscale(blocks):
    """Block grid (bh, bw, ...) to texels (4 bh, 4 bw, ...): PVRTC's
    bilinear blend of the four nearest block colours, wrapping."""
    bh, bw = blocks.shape[:2]
    h, w = 4 * bh, 4 * bw
    xs = (np.arange(w) - 2) % w
    ys = (np.arange(h) - 2) % h
    x0, fx = xs // 4, (xs % 4) / 4.0
    y0, fy = ys // 4, (ys % 4) / 4.0
    x1, y1 = (x0 + 1) % bw, (y0 + 1) % bh
    extra = (slice(None),) * 0 + (None,) * (blocks.ndim - 2)
    fx = fx[(None, slice(None)) + extra]
    fy = fy[(slice(None), None) + extra]
    top = blocks[y0][:, x0] * (1 - fx) + blocks[y0][:, x1] * fx
    bot = blocks[y1][:, x0] * (1 - fx) + blocks[y1][:, x1] * fx
    return top * (1 - fy) + bot * fy


def upscale_t(tex, bh, bw):
    """The transpose of [`upscale`] (texels back onto the block grid)."""
    h, w = tex.shape[:2]
    xs = (np.arange(w) - 2) % w
    ys = (np.arange(h) - 2) % h
    x0, fx = xs // 4, (xs % 4) / 4.0
    y0, fy = ys // 4, (ys % 4) / 4.0
    x1, y1 = (x0 + 1) % bw, (y0 + 1) % bh
    out = np.zeros((bh, bw) + tex.shape[2:])
    for yy, wy in ((y0, 1 - fy), (y1, fy)):
        for xx, wx in ((x0, 1 - fx), (x1, fx)):
            wgt = wy[:, None] * wx[None, :]
            if tex.ndim == 3:
                wgt = wgt[:, :, None]
            np.add.at(out, (yy[:, None], xx[None, :]), tex * wgt)
    return out


def _decode_colours(qa, qb):
    """Quantised A (R5 G5 B4) and B (R5 G5 B5) to 0..255 floats."""
    a = np.stack([_expand(qa[..., 0], 5), _expand(qa[..., 1], 5), _expand(qa[..., 2], 4)], -1)
    b = np.stack([_expand(qb[..., 0], 5), _expand(qb[..., 1], 5), _expand(qb[..., 2], 5)], -1)
    return a, b


def decode(qa, qb, mod):
    """The texture the 2700G draws from the blocks: (h, w, 3) floats."""
    a, b = _decode_colours(qa, qb)
    ua, ub = upscale(a), upscale(b)
    wgt = WEIGHTS[mod][..., None]
    return ua * (1 - wgt) + ub * wgt


def _pick_mod(img, ua, ub):
    best, err = None, None
    for k, wv in enumerate(WEIGHTS):
        e = ((ua * (1 - wv) + ub * wv - img) ** 2).sum(-1)
        if best is None:
            best, err = np.zeros(e.shape, np.int64), e
        else:
            better = e < err
            best[better], err[better] = k, e[better]
    return best


def _solve(img, wmap, a, b, iters=25):
    """Least squares for continuous A, B (each (bh, bw, 3)) with the
    weights fixed: minimise |(1-w) U a + w U b - img|^2, conjugate
    gradients on the normal equations, every channel at once."""
    bh, bw = a.shape[:2]
    w = wmap[..., None]

    def op(x):
        xa, xb = x
        return upscale(xa) * (1 - w) + upscale(xb) * w

    def op_t(r):
        return (upscale_t(r * (1 - w), bh, bw), upscale_t(r * w, bh, bw))

    def dot(p, q):
        return sum((pi * qi).sum() for pi, qi in zip(p, q))

    x = (a.copy(), b.copy())
    r = op_t(img - op(x))
    p = r
    rr = dot(r, r)
    for _ in range(iters):
        if rr < 1e-9:
            break
        ap = op_t(op(p))
        alpha = rr / max(dot(p, ap), 1e-12)
        x = tuple(xi + alpha * pi for xi, pi in zip(x, p))
        r = tuple(ri - alpha * api for ri, api in zip(r, ap))
        rr2 = dot(r, r)
        p = tuple(ri + (rr2 / rr) * pi for ri, pi in zip(r, p))
        rr = rr2
    return x


def pack_blocks(qa, qb, mod):
    """The 2700G's words: each block's modulation word, then its colour
    word (run T13: that order), blocks in twiddled order (x in the odd
    bits, run T13b), a texel's 2 bits at 2 * (4 y + x) in its block."""
    bh, bw = qa.shape[:2]
    words = np.zeros(2 * bh * bw, np.uint32)
    m = mod.reshape(bh, 4, bw, 4).transpose(0, 2, 1, 3).reshape(bh, bw, 16).astype(np.uint64)
    modw = (m << (2 * np.arange(16, dtype=np.uint64))).sum(-1)
    a = (1 << 15) | qa[..., 0] << 10 | qa[..., 1] << 5 | qa[..., 2] << 1
    b = (1 << 31) | qb[..., 0] << 26 | qb[..., 1] << 21 | qb[..., 2] << 16
    colw = (a | b).astype(np.uint64)
    for by in range(bh):
        for bx in range(bw):
            idx = 0
            for k in range(8):
                idx |= ((by >> k) & 1) << (2 * k) | ((bx >> k) & 1) << (2 * k + 1)
            words[2 * idx] = modw[by, bx]
            words[2 * idx + 1] = colw[by, bx]
    return words


def encode(img, passes=4):
    """An (h, w, 3) uint8 texture (square, a power of two, 8 or more a side)
    to quantised A, B and the modulation."""
    img = img.astype(np.float64)
    h, w = img.shape[:2]
    bh, bw = h // 4, w // 4
    cells = img.reshape(bh, 4, bw, 4, 3).transpose(0, 2, 1, 3, 4).reshape(bh, bw, 16, 3)
    mean = cells.mean(2)
    # each cell's spread along its main axis: the first guess
    d = cells - mean[:, :, None, :]
    cov = np.einsum('ijkc,ijkd->ijcd', d, d)
    _, vecs = np.linalg.eigh(cov)
    axis = vecs[..., -1]
    proj = np.einsum('ijkc,ijc->ijk', d, axis)
    lo, hi = proj.min(2), proj.max(2)
    a = mean + axis * lo[..., None]
    b = mean + axis * hi[..., None]
    for _ in range(passes):
        qa = np.stack([_quant(a[..., 0], 5), _quant(a[..., 1], 5), _quant(a[..., 2], 4)], -1)
        qb = np.stack([_quant(b[..., 0], 5), _quant(b[..., 1], 5), _quant(b[..., 2], 5)], -1)
        ea, eb = _decode_colours(qa, qb)
        mod = _pick_mod(img, upscale(ea), upscale(eb))
        a, b = _solve(img, WEIGHTS[mod], a, b)
        a, b = np.clip(a, 0, 255), np.clip(b, 0, 255)
    qa = np.stack([_quant(a[..., 0], 5), _quant(a[..., 1], 5), _quant(a[..., 2], 4)], -1)
    qb = np.stack([_quant(b[..., 0], 5), _quant(b[..., 1], 5), _quant(b[..., 2], 5)], -1)
    ea, eb = _decode_colours(qa, qb)
    mod = _pick_mod(img, upscale(ea), upscale(eb))
    return qa, qb, mod


def to_rgb565(img):
    """What the game draws today (RGB565), for the fair comparison."""
    img = img.astype(np.int64)
    r, g, b = img[..., 0] >> 3, img[..., 1] >> 2, img[..., 2] >> 3
    return np.stack([r * 8 + r // 4, g * 4 + g // 16, b * 8 + b // 4], -1).astype(np.float64)


def psnr(x, y):
    mse = ((x.astype(np.float64) - y.astype(np.float64)) ** 2).mean()
    return 99.0 if mse == 0 else 10 * np.log10(255.0 ** 2 / mse)
