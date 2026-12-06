"""R428: Half-Life's studio models (version 10) read on the PC, from the
owner's own game files (read only; nothing of them goes into the repo).

What the detail levels need: every body part's models with their
vertices (each bound to one bone, in that bone's space), normals, and
triangle commands (strips and fans of corners: vertex, normal, s, t),
the textures, and the bones posed at any sequence frame. Layouts as in
Xash3D FWGS's engine/studio.h (version 10, 32-bit little endian).
"""

import math
import os
import struct

import numpy as np

HDR = '<4si64si15f' + 'i' * 27
BONE = '<32sii6i6f6f'           # 112 bytes
MODEL = '<64sifiiiiiiiiii'      # 112 bytes
MESH = '<iiiii'                 # 20 bytes
TEX = '<64sIiii'                # 80 bytes
SEQ_SIZE = 176
SEQGROUP_SIZE = 104

assert struct.calcsize(BONE) == 112 and struct.calcsize(MODEL) == 112


def _name(b):
    return b.split(b'\0')[0].decode('latin1')


class Mesh:
    def __init__(self, skinref, cmds):
        self.skinref = skinref
        # [(fan, [(vert, norm, s, t), ...]), ...]
        self.cmds = cmds

    def triangles(self):
        """The commands as triangles of corners, in the engine's winding
        (R_StudioDrawPoints: strips flip every other triangle)."""
        out = []
        for fan, c in self.cmds:
            for i in range(2, len(c)):
                if fan:
                    out.append((c[0], c[i - 1], c[i]))
                elif i % 2:
                    out.append((c[i - 1], c[i - 2], c[i]))
                else:
                    out.append((c[i - 2], c[i - 1], c[i]))
        return out


class Model:
    def __init__(self, name, verts, vbone, norms, nbone, meshes):
        self.name = name
        self.verts = verts      # (n, 3) float, in the bone's space
        self.vbone = vbone      # (n,) bone of each vertex
        self.norms = norms
        self.nbone = nbone
        self.meshes = meshes


class Studio:
    def __init__(self, path):
        self.path = path
        d = open(path, 'rb').read()
        h = struct.unpack_from(HDR, d)
        if h[0] != b'IDST' or h[1] != 10:
            raise ValueError('%s: not a version 10 studio model' % path)
        self.name = _name(h[2])
        self.length = h[3]
        (self.numbones, boneindex, _nbc, _bci, _nhb, _hbi, self.numseq, seqindex,
         self.numseqgroups, seqgroupindex, numtextures, textureindex, _tdi,
         numskinref, numskinfamilies, skinindex, numbodyparts, bodypartindex) = h[20:38]
        self.data = d
        self.bones = []
        for k in range(self.numbones):
            b = struct.unpack_from(BONE, d, boneindex + 112 * k)
            self.bones.append({'name': _name(b[0]), 'parent': b[1],
                               'value': b[9:15], 'scale': b[15:21]})
        self.seqs = []
        for k in range(self.numseq):
            o = seqindex + SEQ_SIZE * k
            label = _name(d[o:o + 32])
            fps, = struct.unpack_from('<f', d, o + 32)
            numframes, = struct.unpack_from('<i', d, o + 56)
            animindex, = struct.unpack_from('<i', d, o + 124)
            seqgroup, = struct.unpack_from('<i', d, o + 156)
            numblends, = struct.unpack_from('<i', d, o + 120)
            self.seqs.append({'label': label, 'fps': fps, 'frames': numframes,
                              'anim': animindex, 'group': seqgroup, 'blends': numblends})
        self.groupdata = []
        for k in range(self.numseqgroups):
            self.groupdata.append(struct.unpack_from('<i', d, seqgroupindex + SEQGROUP_SIZE * k + 100)[0])
        # the textures: in the model, or in its "t" file
        td, tn, ti, sr, sf, si = d, numtextures, textureindex, numskinref, numskinfamilies, skinindex
        if numtextures == 0:
            tpath = path[:-4] + 't.mdl'
            td = open(tpath, 'rb').read()
            th = struct.unpack_from(HDR, td)
            tn, ti = th[30], th[31]
            sr, sf, si = th[33], th[34], th[35]
        self.textures = []
        for k in range(tn):
            name, flags, w, hgt, idx = struct.unpack_from(TEX, td, ti + 80 * k)
            pix = np.frombuffer(td, np.uint8, w * hgt, idx).reshape(hgt, w)
            pal = np.frombuffer(td, np.uint8, 768, idx + w * hgt).reshape(256, 3)
            self.textures.append({'name': _name(name), 'flags': flags, 'w': w, 'h': hgt,
                                  'rgb': pal[pix]})
        self.skins = [list(struct.unpack_from('<%dh' % sr, td, si + 2 * sr * f)) for f in range(sf)]
        self.bodyparts = []
        for k in range(numbodyparts):
            o = bodypartindex + 76 * k
            bname = _name(d[o:o + 64])
            nummodels, base, modelindex = struct.unpack_from('<iii', d, o + 64)
            models = [self._model(modelindex + 112 * m) for m in range(nummodels)]
            self.bodyparts.append({'name': bname, 'base': base, 'models': models,
                                   'offsets': [modelindex + 112 * m for m in range(nummodels)]})

    def _model(self, o):
        d = self.data
        m = struct.unpack_from(MODEL, d, o)
        name = _name(m[0])
        nummesh, meshindex, numverts, vinfo, vidx, numnorms, ninfo, nidx = m[3:11]
        verts = np.frombuffer(d, '<f4', numverts * 3, vidx).reshape(-1, 3).astype(np.float64)
        vbone = np.frombuffer(d, np.uint8, numverts, vinfo).astype(np.int32)
        norms = np.frombuffer(d, '<f4', numnorms * 3, nidx).reshape(-1, 3).astype(np.float64)
        nbone = np.frombuffer(d, np.uint8, numnorms, ninfo).astype(np.int32)
        meshes = []
        for k in range(nummesh):
            numtris, triindex, skinref, _nn, _ = struct.unpack_from(MESH, d, meshindex + 20 * k)
            cmds, at = [], triindex
            while True:
                n, = struct.unpack_from('<h', d, at)
                at += 2
                if n == 0:
                    break
                fan = n < 0
                n = abs(n)
                c = [struct.unpack_from('<4h', d, at + 8 * i) for i in range(n)]
                at += 8 * n
                cmds.append((fan, c))
            meshes.append(Mesh(skinref, cmds))
        return Model(name, verts, vbone, norms, nbone, meshes)

    def model_offset(self, bi, mi):
        """The part's model record's offset in the file (the engine's
        m_pSubModel, from the header)."""
        return self.bodyparts[bi]['offsets'][mi]

    # -- poses -------------------------------------------------------------

    def _animvalue(self, at, frame):
        d = self.data
        k = frame
        while True:
            valid, total = d[at], d[at + 1]
            if total == 0:
                return 0
            if total > k:
                break
            k -= total
            at += 2 * (valid + 1)
        if valid > k:
            return struct.unpack_from('<h', d, at + 2 * (k + 1))[0]
        return struct.unpack_from('<h', d, at + 2 * valid)[0]

    def pose(self, seq=0, frame=0):
        """Each bone's 3 x 4 matrix (model space) at the sequence's frame,
        as R_StudioCalcBoneAdj-free StudioCalcRotations: the bone's value
        plus its channels' decoded value times its scale; blend 0."""
        s = self.seqs[seq]
        if s['group'] != 0:
            raise ValueError('sequence %d is in group file %d' % (seq, s['group']))
        base = self.groupdata[0] + s['anim']
        frame = max(0, min(frame, s['frames'] - 1))
        mats = np.zeros((self.numbones, 3, 4))
        for b, bone in enumerate(self.bones):
            off = struct.unpack_from('<6H', self.data, base + 12 * b)
            v = list(bone['value'])
            for j in range(6):
                if off[j]:
                    v[j] += self._animvalue(base + 12 * b + off[j], frame) * bone['scale'][j]
            m = np.zeros((3, 4))
            m[:, :3] = _quat_matrix(_angle_quat(v[3:6]))
            m[:, 3] = v[0:3]
            p = bone['parent']
            if p >= 0:
                pm = mats[p]
                m = np.concatenate([pm[:, :3] @ m[:, :3], (pm[:, :3] @ m[:, 3] + pm[:, 3])[:, None]], 1)
            mats[b] = m
        return mats


def _angle_quat(a):
    sy, cy = math.sin(a[2] * 0.5), math.cos(a[2] * 0.5)
    sp, cp = math.sin(a[1] * 0.5), math.cos(a[1] * 0.5)
    sr, cr = math.sin(a[0] * 0.5), math.cos(a[0] * 0.5)
    return (sr * cp * cy - cr * sp * sy, cr * sp * cy + sr * cp * sy,
            cr * cp * sy - sr * sp * cy, cr * cp * cy + sr * sp * sy)


def _quat_matrix(q):
    x, y, z, w = q
    return np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - w * z), 2 * (x * z + w * y)],
        [2 * (x * y + w * z), 1 - 2 * (x * x + z * z), 2 * (y * z - w * x)],
        [2 * (x * z - w * y), 2 * (y * z + w * x), 1 - 2 * (x * x + y * y)]])


def posed(model, mats, which='verts'):
    """The model's vertices (or normals) in model space at a pose."""
    pts = getattr(model, which)
    bones = model.vbone if which == 'verts' else model.nbone
    r = mats[bones, :, :3]
    out = np.einsum('nij,nj->ni', r, pts)
    if which == 'verts':
        out += mats[bones, :, 3]
    return out


def find_models(valve):
    """The game's studio models: not the texture files ("t") or the
    sequence-group files ("01"), which have no body of their own."""
    out = []
    folder = os.path.join(valve, 'models')
    for f in sorted(os.listdir(folder)):
        p = os.path.join(folder, f)
        if not f.endswith('.mdl'):
            continue
        with open(p, 'rb') as fh:
            if fh.read(4) != b'IDST':
                continue
        if f.endswith('t.mdl') and os.path.exists(p[:-5] + '.mdl'):
            continue
        out.append(p)
    return out
