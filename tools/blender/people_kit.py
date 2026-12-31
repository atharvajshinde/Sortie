"""Geometry and pictures for `people.py`: the MakeHuman body, triangle meshes with weights, clipping,
simple solids, a texture-space rasteriser and a small glTF writer.

Axes everywhere: +X the person's left, +Y up, +Z forward, as in the game. "Canonical" positions are those of
the unchanged base mesh in decimetres. Every vertex keeps its own, so that one rule ("a pocket is here", "lips
are here") holds for every body.
"""

from __future__ import annotations

import json
import math
import struct
from pathlib import Path

import bpy
import numpy as np

RAW = Path(__file__).resolve().parents[2] / "assets/raw/makehuman"

JOINTS = ["Hips", "Spine", "Chest", "Neck", "Head", "ShoulderL", "UpperArmL", "ForearmL", "HandL", "FingersL", "ShoulderR", "UpperArmR",
          "ForearmR", "HandR", "FingersR", "ThighL", "ShinL", "FootL", "ThighR", "ShinR", "FootR"]
JOINT = {n: i for i, n in enumerate(JOINTS)}


def V(*a):
    return np.array(a, float)


def unit(v):
    v = np.asarray(v, float)
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-12)


def smooth(a, b, x):
    t = np.clip((np.asarray(x, float) - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def turn(axis, deg):
    """Rotation matrix about `axis`."""
    x, y, z = unit(axis)
    a = math.radians(deg)
    k = np.array([[0, -z, y], [z, 0, -x], [-y, x, 0]])
    return np.eye(3) + math.sin(a) * k + (1 - math.cos(a)) * k @ k


def joint_of(bone: str) -> int:
    side = "R" if bone.endswith(".R") else "L"
    b = bone.split(".")[0]
    for keys, name in (
        (("root", "pelvis"), "Hips"), (("spine05", "spine04", "spine03"), "Spine"), (("spine02", "spine01", "breast"), "Chest"),
        (("neck",), "Neck"), (("clavicle", "shoulder"), "Shoulder" + side), (("upperarm",), "UpperArm" + side),
        (("lowerarm",), "Forearm" + side), (("wrist", "metacarpal", "finger1"), "Hand" + side), (("finger",), "Fingers" + side),
        (("upperleg",), "Thigh" + side), (("lowerleg",), "Shin" + side), (("foot", "toe"), "Foot" + side),
    ):
        if b.startswith(keys):
            return JOINT[name]
    return JOINT["Head"]


# --------------------------------------------------------------------------
# The base mesh
# --------------------------------------------------------------------------
class Base:
    """Base mesh, skeleton and weights of MakeHuman."""

    HEADS = {"Hips": None, "Spine": "spine04", "Chest": "spine02", "Neck": "neck01", "Head": "head", "Shoulder": "clavicle", "UpperArm": "upperarm01",
             "Forearm": "lowerarm01", "Hand": "wrist", "Fingers": None, "Thigh": "upperleg01", "Shin": "lowerleg01", "Foot": "foot"}

    def __init__(self):
        verts, uvs, self.faces, group = [], [], {}, ""
        for line in open(RAW / "base.obj", encoding="utf-8"):
            t = line.split()
            if not t:
                continue
            if t[0] == "v":
                verts.append([float(x) for x in t[1:4]])
            elif t[0] == "vt":
                uvs.append([float(x) for x in t[1:3]])
            elif t[0] == "g":
                group = t[1]
            elif t[0] == "f":
                self.faces.setdefault(group, []).append([[int(x) - 1 for x in c.split("/")[:2]] for c in t[1:]])
        self.v, self.uv = np.array(verts), np.array(uvs)
        skel = json.load(open(RAW / "default.mhskel", encoding="utf-8"))
        self.bones, self.places = skel["bones"], skel["joints"]
        self.bone_weights = json.load(open(RAW / "default_weights.mhw", encoding="utf-8"))["weights"]
        self.w = np.zeros((len(self.v), len(JOINTS)))
        for bone, pairs in self.bone_weights.items():
            ids, w = np.array([p[0] for p in pairs], int), np.array([p[1] for p in pairs])
            np.add.at(self.w[:, joint_of(bone)], ids, w)
        self.w /= np.maximum(self.w.sum(1, keepdims=True), 1e-9)
        # A shoulder that drops must not leave a step beside the neck.
        near = 1 - smooth(0.3, 1.0, np.abs(self.v[:, 0]))
        for s in "LR":
            part = self.w[:, JOINT["Shoulder" + s]] * near
            self.w[:, JOINT["Shoulder" + s]] -= part
            self.w[:, JOINT["Chest"]] += part

    def target(self, name):
        d = np.zeros_like(self.v)
        for line in open(RAW / f"targets/{name}.target", encoding="utf-8"):
            t = line.split()
            if len(t) == 4 and t[0][0] != "#":
                d[int(t[0])] = [float(x) for x in t[1:]]
        return d

    def bone(self, v, name, end="head"):
        return v[self.places[self.bones[name][end]]].mean(0)

    def joints(self, v):
        out = np.zeros((len(JOINTS), 3))
        for i, n in enumerate(JOINTS):
            side = f".{n[-1]}" if n[-1] in "LR" else ""
            key = n[:-1] if side else n
            if key == "Hips":
                out[i] = 0.5 * (self.bone(v, "upperleg01.L") + self.bone(v, "upperleg01.R"))
            elif key == "Fingers":
                out[i] = np.mean([self.bone(v, f"finger{k}-1{side}") for k in (2, 3, 4, 5)], axis=0)
            else:
                out[i] = self.bone(v, self.HEADS[key] + side)
        return out

    def curl(self, v, bends, thumb):
        """Bends the fingers of both hands of `v`. `bends` are degrees for the three joints of a finger; `thumb`
        is how far the thumb closes over them. The fingers of the base mesh are spread like a fan; they come
        together first. `grip` keeps the middle of the ring that each finger makes."""
        out, self.grip = v.copy(), {}
        for side, s in ((".L", 1.0), (".R", -1.0)):
            knuckle = {k: self.bone(v, f"finger{k}-1{side}") for k in (2, 3, 4, 5)}
            wrist = self.bone(v, "wrist" + side)
            across = unit(knuckle[5] - knuckle[2])
            along = unit(np.mean(list(knuckle.values()), 0) - wrist)
            palm = unit(np.cross(across, along)) * s  # Points out of the palm.
            total, moved = np.zeros(len(v)), np.zeros_like(v)
            for k in (1, 2, 3, 4, 5):
                m, ring = np.eye(4), []
                d = self.bone(v, f"finger{k}-3{side}") - self.bone(v, f"finger{k}-1{side}")
                fan = math.degrees(math.atan2(np.cross(along, d) @ palm, along @ d))
                together = turn(palm, s * 0.8 * (3.5 - k) - fan) if k > 1 else np.eye(3)
                for b in (1, 2, 3):
                    name = f"finger{k}-{b}{side}"
                    head = self.bone(v, name)
                    if k == 1:
                        d = unit(self.bone(v, name, "tail") - head)
                        axis, deg = np.cross(d, unit(palm + 0.9 * across - 0.15 * along)), thumb[b - 1]
                    else:
                        # Outer fingers close a little more, as in a real relaxed hand.
                        axis, deg = np.cross(along, palm), bends[b - 1] * (1.0 + 0.07 * (k - 3))
                    r = np.eye(4)
                    r[:3, :3] = turn(axis, deg) @ (together if b == 1 else np.eye(3))
                    r[:3, 3] = head - r[:3, :3] @ head
                    ring.append(m[:3, :3] @ head + m[:3, 3])
                    m = m @ r
                    end = m[:3, :3] @ self.bone(v, name, "tail") + m[:3, 3]
                    pairs = self.bone_weights.get(name, [])
                    ids, w = np.array([p[0] for p in pairs], int), np.array([p[1] for p in pairs])
                    moved[ids] += w[:, None] * (v[ids] @ m[:3, :3].T + m[:3, 3])
                    total[ids] += w
                self.grip[k, side[1]] = np.mean([*ring, end], 0)
            t = np.minimum(total, 1.0)[:, None]
            out = np.where(total[:, None] > 0, v * (1 - t) + moved, out)
        return out


# --------------------------------------------------------------------------
# Meshes
# --------------------------------------------------------------------------
class Mesh:
    """Triangles with positions `p`, canonical positions `c`, joint weights `w` and texture corners `uv`
    (triangles x 3 x 2, metres until the atlas is packed)."""

    def __init__(self, p, t, c=None, w=None, uv=None):
        self.p, self.t = np.asarray(p, float), np.asarray(t, int).reshape(-1, 3)
        self.c = self.p.copy() if c is None else np.asarray(c, float)
        self.w = np.zeros((len(self.p), len(JOINTS))) if w is None else np.asarray(w, float)
        self.uv = None if uv is None else np.asarray(uv, float)

    def copy(self):
        return Mesh(self.p.copy(), self.t.copy(), self.c.copy(), self.w.copy(), None if self.uv is None else self.uv.copy())

    def rigid(self, joint):
        self.w = np.zeros((len(self.p), len(JOINTS)))
        self.w[:, JOINT[joint]] = 1.0
        return self

    def moved(self, m, at=(0, 0, 0)):
        o = self.copy()
        m = np.asarray(m, float)
        o.p = o.p @ m.T + V(*at)
        if np.linalg.det(m) < 0:
            o.t = o.t[:, ::-1]
            o.uv = None if o.uv is None else o.uv[:, ::-1]
        return o

    def normals(self):
        return normals(self.p, self.t)

    def tidy(self):
        used, back = np.unique(self.t, return_inverse=True)
        return Mesh(self.p[used], back.reshape(-1, 3), self.c[used], self.w[used], self.uv)


def normals(p, t):
    """Smooth normals. Vertices in one place share theirs, so that texture seams do not show."""
    n = np.cross(p[t[:, 1]] - p[t[:, 0]], p[t[:, 2]] - p[t[:, 0]])
    _, same = np.unique(np.round(p * 1e5).astype(np.int64), axis=0, return_inverse=True)
    same = same.ravel()
    out = np.zeros((same.max() + 1, 3))
    for k in range(3):
        a, b = p[t[:, (k + 1) % 3]] - p[t[:, k]], p[t[:, (k + 2) % 3]] - p[t[:, k]]
        ang = np.arccos(np.clip((unit(a) * unit(b)).sum(1), -1, 1))
        np.add.at(out, same[t[:, k]], unit(n) * ang[:, None])
    return unit(out)[same]


def crisp(m: Mesh, most_deg=38.0) -> np.ndarray:
    """Normals per triangle corner that do not run round edges sharper than `most_deg`."""
    n = np.cross(m.p[m.t[:, 1]] - m.p[m.t[:, 0]], m.p[m.t[:, 2]] - m.p[m.t[:, 0]])
    face = unit(n)
    _, same = np.unique(np.round(m.p * 1e5).astype(np.int64), axis=0, return_inverse=True)
    corner = same.ravel()[m.t].ravel()
    tri = np.repeat(np.arange(len(m.t)), 3)
    order = np.argsort(corner, kind="stable")
    ends = np.flatnonzero(np.diff(corner[order])) + 1
    out = np.zeros((len(corner), 3))
    least = np.cos(np.radians(most_deg))
    for ids in np.split(order, ends):
        f = tri[ids]
        near = (face[f] @ face[f].T) > least
        out[ids] = near @ n[f]
    return unit(out).reshape(-1, 3, 3)


def edged(m: Mesh, most_deg=38.0) -> Mesh:
    """`m` with vertices of their own on both sides of sharp edges. They lie 0.03 mm apart, so `normals` does not run
    round the edge."""
    _, same = np.unique(np.round(m.p * 1e5).astype(np.int64), axis=0, return_inverse=True)
    t = same.ravel()[m.t]
    face = unit(np.cross(m.p[m.t[:, 1]] - m.p[m.t[:, 0]], m.p[m.t[:, 2]] - m.p[m.t[:, 0]]))
    group = {i: i for i in range(3 * len(t))}

    def top(i):
        while group[i] != i:
            group[i] = group[group[i]]
            i = group[i]
        return i

    least, seen = np.cos(np.radians(most_deg)), {}
    for f, tri in enumerate(t.tolist()):
        for k in range(3):
            a, b = tri[k], tri[(k + 1) % 3]
            ca, cb = 3 * f + k, 3 * f + (k + 1) % 3
            for g, oa, ob in seen.get((min(a, b), max(a, b)), ()):
                if face[f] @ face[g] > least:
                    group[top(ca if a < b else cb)] = top(oa)
                    group[top(cb if a < b else ca)] = top(ob)
            seen.setdefault((min(a, b), max(a, b)), []).append((f, *((ca, cb) if a < b else (cb, ca))))
    _, first, new = np.unique([top(i) for i in range(3 * len(t))], return_index=True, return_inverse=True)
    new = new.ravel()
    old = m.t.ravel()[first]
    lean = np.zeros((len(first), 3))
    np.add.at(lean, new, np.repeat(face, 3, 0))
    return Mesh(m.p[old] - unit(lean) * 3e-5, new.reshape(-1, 3), m.c[old], m.w[old], m.uv)


def join(meshes):
    meshes = [m for m in meshes if len(m.t)]
    at = np.cumsum([0] + [len(m.p) for m in meshes])
    uv = None if any(m.uv is None for m in meshes) else np.concatenate([m.uv for m in meshes])
    return Mesh(np.concatenate([m.p for m in meshes]), np.concatenate([m.t + a for m, a in zip(meshes, at)]),
                np.concatenate([m.c for m in meshes]), np.concatenate([m.w for m in meshes]), uv)


def triangles(faces):
    """Quads to triangles, with texture corners: ids, uv ids."""
    t, u = [], []
    for f in faces:
        for k in range(1, len(f) - 1):
            q = (f[0], f[k], f[k + 1])
            t.append([a for a, _ in q])
            u.append([b for _, b in q])
    return np.array(t), np.array(u)


def relax(p, t, rounds, hold=None, amount=0.5):
    """Laplacian smoothing. `hold` is 1 where a vertex must stay."""
    e = np.unique(np.sort(np.concatenate([t[:, [0, 1]], t[:, [1, 2]], t[:, [2, 0]]]), axis=1), axis=0)
    deg = np.bincount(e.ravel(), minlength=len(p)).astype(float)
    k = amount * (1.0 if hold is None else (1.0 - np.asarray(hold))[:, None])
    p = p.copy()
    for _ in range(rounds):
        s = np.zeros_like(p)
        np.add.at(s, e[:, 0], p[e[:, 1]])
        np.add.at(s, e[:, 1], p[e[:, 0]])
        p += k * (s / np.maximum(deg, 1.0)[:, None] - p)
    return p


def clip(m: Mesh, field) -> tuple[Mesh, np.ndarray]:
    """The part of `m` where `field` (one value per vertex) is above zero, cut exactly along the line."""
    f = np.where(np.abs(field) < 1e-7, 1e-7, field)
    up = f[m.t] > 0
    n = up.sum(1)
    vals = [m.p, m.c, m.w, f[:, None]]
    new = {}
    extra = [[] for _ in vals]
    count = len(m.p)

    def cut(a, b):
        nonlocal count
        key = (min(a, b), max(a, b))
        if key not in new:
            s = f[a] / (f[a] - f[b])
            for e, v in zip(extra, vals):
                e.append(v[a] + s * (v[b] - v[a]))
            new[key] = (count, None)
            count += 1
        return new[key][0]

    tri, uvs = [m.t[n == 3]], [] if m.uv is None else [m.uv[n == 3]]
    t2, uv2 = [], []
    for i in np.nonzero((n == 1) | (n == 2))[0]:
        t = m.t[i]
        lone = int(np.nonzero(up[i] == (n[i] == 1))[0][0])
        a, b, c = t[lone], t[(lone + 1) % 3], t[(lone + 2) % 3]
        ab, ac = cut(a, b), cut(a, c)
        if m.uv is not None:
            ua, ub, uc = m.uv[i, lone], m.uv[i, (lone + 1) % 3], m.uv[i, (lone + 2) % 3]
            uab, uac = ua + (ub - ua) * f[a] / (f[a] - f[b]), ua + (uc - ua) * f[a] / (f[a] - f[c])
        if n[i] == 1:
            t2.append((a, ab, ac))
            if m.uv is not None:
                uv2.append((ua, uab, uac))
        else:
            t2 += [(ab, b, c), (ab, c, ac)]
            if m.uv is not None:
                uv2 += [(uab, ub, uc), (uab, uc, uac)]
    p, c, w, g = (np.concatenate([v, np.array(e).reshape(-1, v.shape[1])]) for v, e in zip(vals, extra))
    t = np.concatenate([tri[0], np.array(t2, int).reshape(-1, 3)])
    uv = None if m.uv is None else np.concatenate([uvs[0], np.array(uv2, float).reshape(-1, 3, 2)])
    used, back = np.unique(t, return_inverse=True)
    return Mesh(p[used], back.reshape(-1, 3), c[used], w[used], uv), g[used, 0]


def patch(m: Mesh, field, high, edge, sink=0.002, soft=0, lift=None) -> Mesh:
    """A layer on `m` where `field` (metres to its border) is positive. It rises from the surface to `high`
    within `edge`, so it needs no separate rim. `soft` rounds of smoothing make it stiffer than the cloth below."""
    a, fa = clip(m, field)
    if edge > 0 and len(a.t):
        # A row of vertices where the slope ends.
        inner, fi = clip(a, fa - edge)
        outer, fo = clip(Mesh(a.p, a.t, a.c, a.w), edge - fa)
        a = join([inner, outer])
        fa = np.concatenate([fi + edge, edge - fo])
        a, fa = weld(a, fa)
    n = a.normals()
    if soft:
        # The border stays on the cloth. Free, it would draw in and leave a gap.
        rim = (fa < edge * 0.5).astype(float)
        a.p = relax(a.p, a.t, soft, rim)
        n = unit(relax(n, a.t, soft))
    h = high(a.c) if callable(high) else high
    rise = np.sqrt(np.clip(fa / max(edge, 1e-6), 0, 1))
    a.p = a.p + n * (rise * (np.asarray(h) + sink) - sink)[:, None]
    a.uv = None
    return a


def weld(m: Mesh, value=None):
    """Joins vertices in one place."""
    _, first, back = np.unique(np.round(m.p * 1e6).astype(np.int64), axis=0, return_index=True, return_inverse=True)
    t = back.ravel()[m.t]
    ok = (t[:, 0] != t[:, 1]) & (t[:, 1] != t[:, 2]) & (t[:, 2] != t[:, 0])
    o = Mesh(m.p[first], t[ok], m.c[first], m.w[first], None if m.uv is None else m.uv[ok])
    return o if value is None else (o, value[first])


# --------------------------------------------------------------------------
# Solids. Metres unless the caller works in canonical units.
# --------------------------------------------------------------------------
def grid(rows, close=False) -> Mesh:
    """Surface through equally long rows of points."""
    r = np.asarray(rows, float)
    a, b = r.shape[:2]
    idx = np.arange(a * b).reshape(a, b)
    if close:
        idx = np.concatenate([idx, idx[:, :1]], axis=1)
    q = np.stack([idx[:-1, :-1], idx[:-1, 1:], idx[1:, 1:], idx[1:, :-1]], -1).reshape(-1, 4)
    m = weld(Mesh(r.reshape(-1, 3), np.concatenate([q[:, [0, 1, 2]], q[:, [0, 2, 3]]])))
    return outward(m)


def outward(m: Mesh) -> Mesh:
    """Faces look away from the middle."""
    a, b, c = (m.p[m.t[:, k]] - m.p.mean(0) for k in range(3))
    if (a * np.cross(b, c)).sum() < 0:
        m.t = m.t[:, ::-1]
    return m


def lathe(profile, n=16) -> Mesh:
    """Turned about +Y; `profile` lists (radius, height)."""
    a = np.arange(n) * 2 * math.pi / n
    return grid([[(r * math.cos(t), y, r * math.sin(t)) for t in a] for r, y in profile], close=True)


def tube(path, r, n=8, caps=True) -> Mesh:
    path = np.asarray(path, float)
    rad = np.broadcast_to(np.asarray(r, float), (len(path),)) if np.ndim(r) < 2 else r
    t = unit(np.gradient(path, axis=0))
    x = unit(np.cross(t[0], V(0.3, 1, 0.2)))
    rows = []
    for q, d, k in zip(path, t, rad):
        x = unit(x - d * float(x @ d))
        y = np.cross(d, x)
        a = np.arange(n) * 2 * math.pi / n
        rows.append(q + k * (np.cos(a)[:, None] * x + np.sin(a)[:, None] * y))
    if caps:
        rows = [np.repeat(path[:1], n, 0), *rows, np.repeat(path[-1:], n, 0)]
    return grid(rows, close=True)


def block(size, bevel=0.0, at=(0, 0, 0), taper=1.0) -> Mesh:
    """Box with cut edges, long along z. `taper` narrows the front."""
    w, h, d = (0.5 * s for s in size)
    b = min(bevel, 0.9 * min(w, h, d))

    def ring(k, z, s):
        x, y = (w - k) * s, (h - k) * s
        return [(x, y - b, z), (x - b, y, z), (b - x, y, z), (-x, y - b, z), (-x, b - y, z), (b - x, -y, z), (x - b, -y, z), (x, b - y, z)]

    rows = [[(0, 0, -d)] * 8, ring(b, -d, 1), ring(0, b - d, 1), ring(0, d - b, taper), ring(b, d, taper), [(0, 0, d)] * 8]
    m = grid(rows, close=True)
    m.p += V(*at)
    return m


def spline(points, n=6):
    """Smooth path through `points` (Catmull-Rom)."""
    p = np.asarray(points, float)
    q = np.concatenate([[2 * p[0] - p[1]], p, [2 * p[-1] - p[-2]]])
    out = []
    for i in range(1, len(q) - 2):
        a, b, c, d = q[i - 1:i + 3]
        for t in np.arange(n) / n:
            out.append(0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (3 * b - a - 3 * c + d) * t**3))
    return np.array([*out, p[-1]])


# --------------------------------------------------------------------------
# Blender
# --------------------------------------------------------------------------
def clear():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def to_blender(name, m: Mesh, uv=True):
    me = bpy.data.meshes.new(name)
    me.from_pydata(m.p.tolist(), [], m.t.tolist())
    if uv and m.uv is not None:
        me.uv_layers.new(name="UVMap").data.foreach_set("uv", m.uv.astype(np.float32).ravel())
    ob = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(ob)
    return ob


def drop(ob):
    me = ob.data
    bpy.data.objects.remove(ob, do_unlink=True)
    bpy.data.meshes.remove(me)


def edit(ob):
    bpy.ops.object.select_all(action="DESELECT")
    ob.select_set(True)
    bpy.context.view_layer.objects.active = ob
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")


def read_uv(me):
    uv = np.empty(len(me.loops) * 2, np.float32)
    me.uv_layers.active.data.foreach_get("uv", uv)
    return uv.reshape(-1, 3, 2).astype(float)


def unwrap(m: Mesh, seams=None, angle=55.0) -> Mesh:
    """Texture corners in metres. `seams` are vertex pairs; without them the parts are split by angle."""
    ob = to_blender("unwrap", m, uv=False)
    me = ob.data
    me.uv_layers.new(name="UVMap")
    if seams is not None:
        cut = {tuple(sorted(e)) for e in seams.tolist()}
        for e in me.edges:
            e.use_seam = tuple(sorted(e.vertices)) in cut
    edit(ob)
    if seams is None:
        bpy.ops.uv.smart_project(angle_limit=math.radians(angle), island_margin=0.0)
    else:
        bpy.ops.uv.unwrap(method="ANGLE_BASED", margin=0.0)
    bpy.ops.object.mode_set(mode="OBJECT")
    o = m.copy()
    o.uv = read_uv(me)
    drop(ob)
    return metric(o)


def islands(m: Mesh):
    """Number of the texture island of each triangle."""
    key = np.round(m.uv.reshape(-1, 2) * 1e5).astype(np.int64)
    key = np.c_[key, m.t.ravel()]
    _, node = np.unique(key, axis=0, return_inverse=True)
    node = node.reshape(-1, 3)
    root = np.arange(node.max() + 1)
    while True:
        low = root[node].min(1)
        new = root.copy()
        for k in range(3):
            np.minimum.at(new, node[:, k], low)
        new = new[new]
        if (new == root).all():
            break
        root = new
    return np.unique(root[node[:, 0]], return_inverse=True)[1].ravel()


def metric(m: Mesh) -> Mesh:
    """Scales every texture island to the size of its surface in metres."""
    isle = islands(m)
    a, b, c = (m.p[m.t[:, k]] for k in range(3))
    solid = 0.5 * np.linalg.norm(np.cross(b - a, c - a), axis=1)
    u, v, w = (m.uv[:, k] for k in range(3))
    flat = 0.5 * np.abs((v[:, 0] - u[:, 0]) * (w[:, 1] - u[:, 1]) - (v[:, 1] - u[:, 1]) * (w[:, 0] - u[:, 0]))
    k = np.sqrt(np.bincount(isle, solid) / np.maximum(np.bincount(isle, flat), 1e-14))
    m.uv = m.uv * k[isle][:, None, None]
    return m


def thin(m: Mesh, count, keep=None) -> Mesh:
    """At most `count` triangles. `keep` (0 to 1 per vertex) says where to save them last. Canonical places and
    weights come from the nearest point of the full mesh."""
    if len(m.t) <= count:
        return m.copy()
    from mathutils.bvhtree import BVHTree

    ob = to_blender("thin", m)
    mod = ob.modifiers.new("thin", "DECIMATE")
    mod.use_collapse_triangulate = True
    if keep is not None:
        g = ob.vertex_groups.new(name="keep")
        for i, k in enumerate(1.0 - np.asarray(keep)):
            g.add([i], 0.15 + 0.85 * float(k), "REPLACE")
        mod.vertex_group, mod.vertex_group_factor = "keep", 1.0
    ratio = count / len(m.t)
    for step in range(12):
        if step == 8 and keep is not None:
            # What is to be kept leaves too little to save elsewhere.
            mod.vertex_group, ratio = "", count / len(m.t)
        mod.ratio = ratio
        me = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
        n = sum(len(f.vertices) - 2 for f in me.polygons)
        if n <= count:
            break
        ratio *= 0.97 * count / n
    me.calc_loop_triangles()
    p = np.array([v.co[:] for v in me.vertices])
    t = np.array([l.vertices[:] for l in me.loop_triangles])
    layer = me.uv_layers.active.data
    uv = np.array([[layer[i].uv[:] for i in l.loops] for l in me.loop_triangles])
    drop(ob)
    tree = BVHTree.FromPolygons(m.p.tolist(), m.t.tolist())
    hit = [tree.find_nearest(q) for q in p.tolist()]
    uv = same_island(m, p, t, uv, tree)
    tri = m.t[[h[2] for h in hit]]
    at = np.array([h[0][:] for h in hit])
    k = barycentric(at, m.p[tri])
    return Mesh(p, t, (m.c[tri] * k[..., None]).sum(1), (m.w[tri] * k[..., None]).sum(1), uv)


def same_island(m: Mesh, p, t, uv, tree):
    """Texture corners of the thinned triangles `t`. Blender pulls some corners across seams. A triangle that has
    one more than a centimetre from its place takes all three from the one island of `m` under its middle."""
    from mathutils.bvhtree import BVHTree

    isle = islands(m)
    # From a little outside, or a thin peak or flap would take the island of its other side.
    out = unit(np.cross(p[t[:, 1]] - p[t[:, 0]], p[t[:, 2]] - p[t[:, 0]])) * 0.004
    under = isle[[tree.find_nearest(q)[2] for q in (p[t].mean(1) + out).tolist()]]
    out = uv.copy()
    side = lambda u: (u[..., 1, 0] - u[..., 0, 0]) * (u[..., 2, 1] - u[..., 0, 1]) - (u[..., 1, 1] - u[..., 0, 1]) * (u[..., 2, 0] - u[..., 0, 0])  # noqa: E731
    solid = 0.5 * np.linalg.norm(np.cross(m.p[m.t[:, 1]] - m.p[m.t[:, 0]], m.p[m.t[:, 2]] - m.p[m.t[:, 0]]), axis=1).sum()
    scale = math.sqrt(solid / max(0.5 * np.abs(side(m.uv)).sum(), 1e-12))
    for k in np.unique(under):
        mine = np.nonzero(isle == k)[0]
        own = BVHTree.FromPolygons(m.p.tolist(), m.t[mine].tolist())
        way = np.sign(side(m.uv[mine]).sum())
        for i in np.nonzero(under == k)[0]:
            new = np.zeros((3, 2))
            for j in range(3):
                at, _, f, _ = own.find_nearest(p[t[i, j]].tolist())
                b = barycentric(np.array([at[:]]), m.p[m.t[mine[f]]][None])
                new[j] = b[0] @ m.uv[mine[f]]
            off = np.linalg.norm(new - uv[i], axis=1).max() * scale
            if off > 0.010 and side(new) * way > 0:
                out[i] = new
    return out


def tinted(low: Mesh, m: Mesh) -> Mesh:
    """`low` with the picture of `m`. Each triangle continues the picture as it lies on the full mesh around its
    middle. Where it would leave that island of the picture it moves a little or shows a smaller piece."""
    from mathutils.bvhtree import BVHTree

    tree, isle = BVHTree.FromPolygons(m.p.tolist(), m.t.tolist()), islands(m)
    o = low.copy()
    o.uv = np.zeros((len(low.t), 3, 2))
    d, e = m.uv[:, 1] - m.uv[:, 0], m.uv[:, 2] - m.uv[:, 0]
    den = d[:, 0] * e[:, 1] - d[:, 1] * e[:, 0]
    den = np.where(np.abs(den) < 1e-14, 1e-14, den)

    def inside(q, mine):
        a = q[:, None] - m.uv[mine, 0][None]
        u = (a[..., 0] * e[mine, 1] - a[..., 1] * e[mine, 0]) / den[mine]
        v = (d[mine, 0] * a[..., 1] - d[mine, 1] * a[..., 0]) / den[mine]
        return bool(((u > -0.01) & (v > -0.01) & (u + v < 1.01)).any(1).all())

    for i, t in enumerate(low.t):
        q = low.p[t]
        at, _, f, _ = tree.find_nearest(q.mean(0).tolist())
        spot = barycentric(np.array([at[:]]), m.p[m.t[f]][None])[0] @ m.uv[f]
        mine = np.nonzero(isle == isle[f])[0]
        size = np.linalg.norm(q - q.mean(0), axis=1).max()
        p, uv = m.p[m.t[mine]].reshape(-1, 3), m.uv[mine].reshape(-1, 2)
        w = np.exp(-((np.linalg.norm(p - np.array(at[:]), axis=1) / (0.6 * size)) ** 2)) + 1e-6
        x = unit(q[1] - q[0])
        plane = np.stack([x, np.cross(unit(np.cross(q[1] - q[0], q[2] - q[0])), x)], 1)
        a = np.concatenate([(p - np.array(at[:])) @ plane, np.ones((len(p), 1))], 1) * w[:, None]
        turn = np.linalg.lstsq(a, uv * w[:, None], rcond=None)[0][:2]
        corners = (q - q.mean(0)) @ plane @ turn
        near = mine[np.argsort(np.linalg.norm(m.p[m.t[mine]].mean(1) - np.array(at[:]), axis=1))[:150]]
        # A place close by that has room is better than a spot: cloth looks the same there.
        spots = [spot, *m.uv[near].mean(1)]
        tries = [(spot, k) for k in (1.0, 0.8)] + [(s, k) for k in (0.8, 0.6, 0.4) for s in spots] + [(spot, 0.2), (spot, 0.0)]
        for s, k in tries:
            o.uv[i] = s + k * corners
            if inside(o.uv[i], mine):
                break
    return o


def barycentric(q, tri):
    a, b, c = tri[:, 0], tri[:, 1], tri[:, 2]
    v0, v1, v2 = b - a, c - a, q - a
    d00, d01, d11 = (v0 * v0).sum(1), (v0 * v1).sum(1), (v1 * v1).sum(1)
    d20, d21 = (v2 * v0).sum(1), (v2 * v1).sum(1)
    den = np.maximum(d00 * d11 - d01 * d01, 1e-20)
    v, w = (d11 * d20 - d01 * d21) / den, (d00 * d21 - d01 * d20) / den
    k = np.clip(np.stack([1 - v - w, v, w], 1), 0, 1)
    return k / np.maximum(k.sum(1, keepdims=True), 1e-9)


def subdivided(quads, layers):
    """Catmull-Clark once: the new quads, and each per-vertex layer (n x k) refined the same way."""
    outs, faces = [], None
    for a in layers:
        got = []
        for k in range(0, a.shape[1], 3):
            part = np.zeros((len(a), 3))
            part[:, :a[:, k:k + 3].shape[1]] = a[:, k:k + 3]
            me = bpy.data.meshes.new("sub")
            me.from_pydata(part.tolist(), [], quads)
            ob = bpy.data.objects.new("sub", me)
            bpy.context.scene.collection.objects.link(ob)
            mod = ob.modifiers.new("s", "SUBSURF")
            mod.levels, mod.boundary_smooth = 1, "PRESERVE_CORNERS"
            e = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
            co = np.empty(len(e.vertices) * 3, np.float32)
            e.vertices.foreach_get("co", co)
            if faces is None:
                faces = [list(f.vertices) for f in e.polygons]
            got.append(co.reshape(-1, 3)[:, :a[:, k:k + 3].shape[1]].astype(float))
            drop(ob)
        outs.append(np.concatenate(got, 1))
    return faces, outs


# --------------------------------------------------------------------------
# Texture space
# --------------------------------------------------------------------------
def raster(uv, layers, size, out=None, cover=None, wide=0.75):
    """Draws triangles in the atlas. `uv` is triangles x 3 x 2 in 0..1 with v up, `layers` triangles x 3 x k.
    Returns the interpolated layers (size x size x k, row 0 at the top) and the triangle of each texel, or -1."""
    k = layers.shape[2]
    out = np.zeros((size, size, k), np.float32) if out is None else out
    cover = np.full((size, size), -1, np.int32) if cover is None else cover
    q = uv * size
    q = np.stack([q[..., 0], size - q[..., 1]], -1) - 0.5
    lo = np.clip(np.floor(q.min(1) - wide), 0, size - 1).astype(int)
    hi = np.clip(np.ceil(q.max(1) + wide), 0, size - 1).astype(int)
    area = (q[:, 1, 0] - q[:, 0, 0]) * (q[:, 2, 1] - q[:, 0, 1]) - (q[:, 1, 1] - q[:, 0, 1]) * (q[:, 2, 0] - q[:, 0, 0])
    span = (hi - lo + 1).max(1)
    order = np.nonzero(np.abs(area) > 1e-9)[0]
    level = np.ceil(np.log2(span[order])).astype(int)
    for lv in np.unique(level):
        ids = order[level == lv]
        n = 1 << lv
        step = max(1, 4_000_000 // (n * n))
        gy, gx = np.mgrid[0:n, 0:n].reshape(2, -1)
        for s in range(0, len(ids), step):
            i = ids[s:s + step]
            x, y = lo[i, 0:1] + gx, lo[i, 1:2] + gy
            a, b, c = q[i, 0], q[i, 1], q[i, 2]
            inv = 1.0 / area[i][:, None]
            l1 = ((x - a[:, 0:1]) * (c - a)[:, 1:2] - (y - a[:, 1:2]) * (c - a)[:, 0:1]) * inv
            l2 = ((b - a)[:, 0:1] * (y - a[:, 1:2]) - (b - a)[:, 1:2] * (x - a[:, 0:1])) * inv
            l0 = 1 - l1 - l2
            # A texel counts if it is inside, or within `wide` texels of an edge and still free.
            slack = [wide * np.linalg.norm(e, axis=1)[:, None] * np.abs(inv) for e in (c - b, a - c, b - a)]
            near = (l0 > -slack[0]) & (l1 > -slack[1]) & (l2 > -slack[2]) & (x < size) & (y < size)
            inside = (l0 >= -1e-6) & (l1 >= -1e-6) & (l2 >= -1e-6)
            for only, strict in ((near & ~inside, False), (near & inside, True)):
                r, g = np.nonzero(only)
                xx, yy = x[r, g], y[r, g]
                if not strict:
                    free = cover[yy, xx] < 0
                    r, g, xx, yy = r[free], g[free], xx[free], yy[free]
                bary = np.clip(np.stack([l0[r, g], l1[r, g], l2[r, g]], 1), 0, 1)
                bary /= bary.sum(1, keepdims=True)
                out[yy, xx] = (layers[i[r]] * bary[..., None]).sum(1)
                cover[yy, xx] = i[r]
    return out, cover


def spread(img, known, rounds):
    """Fills texels round the islands with their neighbours', against seams in the far mip levels."""
    img, known = img.copy(), known.copy()
    for _ in range(rounds):
        total, count = np.zeros_like(img), np.zeros(known.shape, np.float32)
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0), (1, 1), (-1, -1), (1, -1), (-1, 1)):
            k = np.roll(known, (dy, dx), (0, 1))
            total += np.roll(img, (dy, dx), (0, 1)) * k[..., None]
            count += k
        new = ~known & (count > 0)
        if not new.any():
            break
        img[new] = total[new] / count[new][:, None]
        known |= new
    return img


class Noise:
    """Smooth value noise in space, -1 to 1."""

    def __init__(self, seed):
        self.t = np.random.default_rng(seed).uniform(-1, 1, (64, 64, 64)).astype(np.float32)

    def __call__(self, p, scale=1.0):
        q = np.asarray(p, np.float32) * scale
        i = np.floor(q).astype(int)
        f = q - i
        f = f * f * (3 - 2 * f)
        out = 0.0
        for k in range(8):
            o = np.array([k & 1, k >> 1 & 1, k >> 2 & 1])
            j = (i + o) & 63
            w = np.where(o, f, 1 - f).prod(-1)
            out = out + w * self.t[j[..., 0], j[..., 1], j[..., 2]]
        return out

    def layers(self, p, scale=1.0, n=4, gain=0.5):
        return sum(self(np.asarray(p) + 7.3 * k, scale * 2.0**k) * gain**k for k in range(n)) * (1 - gain) / (1 - gain**n) * 1.4


# --------------------------------------------------------------------------
# glTF
# --------------------------------------------------------------------------
def write_glb(path: Path, meshes: dict, skeletons: dict, extras: dict) -> None:
    """One node per mesh with two weights per vertex, and one skin per person. Pictures are separate files.
    `meshes`: name -> (skin name, Mesh); `skeletons`: name -> joint positions."""
    blob, views, accessors = bytearray(), [], []

    def put(a, kind, comp, target=None, bounds=False, norm=False):
        while len(blob) % 4:
            blob.append(0)
        views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": a.nbytes, **({"target": target} if target else {})})
        blob.extend(a.tobytes())
        acc = {"bufferView": len(views) - 1, "componentType": comp, "count": len(a), "type": kind}
        if bounds:
            acc |= {"min": a.min(0).tolist(), "max": a.max(0).tolist()}
        if norm:
            acc["normalized"] = True
        accessors.append(acc)
        return len(accessors) - 1

    nodes, gmeshes, skins, top = [], [], [], []
    skin_of = {}
    for name, at in skeletons.items():
        first = len(nodes)
        for i, j in enumerate(JOINTS):
            nodes.append({"name": f"{name}_{j}", "translation": np.round(at[i], 6).tolist()})
        top += range(first, len(nodes))
        inv = np.tile(np.eye(4, dtype=np.float32), (len(JOINTS), 1, 1))
        inv[:, 3, :3] = -at  # Column-major.
        skin_of[name] = len(skins)
        skins.append({"name": name, "joints": list(range(first, len(nodes))), "inverseBindMatrices": put(inv.reshape(-1, 16), "MAT4", 5126)})
    for name, (skin, m) in meshes.items():
        p, n, uv, j, w, idx = vertices(m)
        gmeshes.append({"name": name, "primitives": [{
            "attributes": {"POSITION": put(p, "VEC3", 5126, 34962, True), "NORMAL": put(n, "VEC3", 5126, 34962), "TEXCOORD_0": put(uv, "VEC2", 5126, 34962),
                           "JOINTS_0": put(j, "VEC4", 5121, 34962), "WEIGHTS_0": put(w, "VEC4", 5126, 34962)},
            "indices": put(idx, "SCALAR", 5123, 34963)}]})
        top.append(len(nodes))
        nodes.append({"name": name, "mesh": len(gmeshes) - 1, "skin": skin_of[skin]})
    while len(blob) % 4:
        blob.append(0)
    doc = {"asset": {"version": "2.0", "generator": "Sortie tools/blender/people.py"}, "scene": 0, "scenes": [{"nodes": top}], "nodes": nodes,
           "meshes": gmeshes, "skins": skins, "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": len(blob)}], "extras": extras}
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    path.write_bytes(struct.pack("<III", 0x46546C67, 2, 20 + len(text) + 8 + len(blob)) + struct.pack("<II", len(text), 0x4E4F534A) + text
                     + struct.pack("<II", len(blob), 0x004E4942) + bytes(blob))


def two_weights(w):
    """The two strongest joints of each vertex, their weights adding up to one. The third weight is taken off both:
    where the second and third joint change places both are then zero, so that neighbours never jump from one
    joint to another and tear the cloth between them."""
    j = np.argsort(-w, axis=1, kind="stable")[:, :3]
    k = np.take_along_axis(w, j, 1)
    k = np.maximum(k[:, :2] - k[:, 2:], 0)
    j = j[:, :2]
    k[:, 0] = np.maximum(k[:, 0], 1e-6)
    k = k / np.maximum(k.sum(1, keepdims=True), 1e-9)
    k[:, 1] = 1.0 - k[:, 0]
    return j, k


def vertices(m: Mesh):
    """One vertex per place and texture corner, ordered by first use."""
    n = m.normals()
    corner = np.c_[np.round(m.uv.reshape(-1, 2) * 65536).astype(np.int64), m.t.ravel()]
    _, first, back = np.unique(corner, axis=0, return_index=True, return_inverse=True)
    order = np.argsort(first)
    rank = np.empty_like(order)
    rank[order] = np.arange(len(order))
    first, idx = first[order], rank[back.ravel()]
    v = m.t.ravel()[first]
    j, w = two_weights(m.w[v])
    uv = m.uv.reshape(-1, 2)[first].copy()
    uv[:, 1] = 1.0 - uv[:, 1]
    pad = lambda a, t: np.concatenate([a, np.zeros_like(a)], 1).astype(t)  # noqa: E731
    return (m.p[v].astype(np.float32), n[v].astype(np.float32), uv.astype(np.float32), pad(j, np.uint8), pad(w, np.float32), idx.astype(np.uint16))
