"""Mesh carving, atlas packing, texel painting and GLB writing for scripted
external airframes (used by `f16c_external.py`).

Everything is in the glTF airframe frame: +X port, +Y up, +Z forward, metres,
origin at the CG. Blender is used for decimation, unwrapping, packing and the
Cycles occlusion bake; geometry lives in numpy arrays in between.
"""

from __future__ import annotations

import json
import math
import multiprocessing
import os
import struct
from typing import Dict, List, Optional, Sequence, Tuple

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector
from mathutils.bvhtree import BVHTree


# --------------------------------------------------------------------------
# Reading the source GLB
# --------------------------------------------------------------------------
_TYPES = {5120: "i1", 5121: "u1", 5122: "<i2", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
_COMPS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


class Glb:
    def __init__(self, path: str):
        raw = open(path, "rb").read()
        n = struct.unpack("<I", raw[12:16])[0]
        self.json = json.loads(raw[20 : 20 + n])
        self.bin = raw[28 + n :]

    def accessor(self, i: int) -> np.ndarray:
        a = self.json["accessors"][i]
        v = self.json["bufferViews"][a["bufferView"]]
        d, c = np.dtype(_TYPES[a["componentType"]]), _COMPS[a["type"]]
        off = v.get("byteOffset", 0) + a.get("byteOffset", 0)
        out = np.ndarray((a["count"], c), d, self.bin, off, (v.get("byteStride", d.itemsize * c), d.itemsize)).copy()
        return out / np.iinfo(d).max if a.get("normalized") else out

    def image_bytes(self, i: int) -> bytes:
        v = self.json["bufferViews"][self.json["images"][i]["bufferView"]]
        o = v.get("byteOffset", 0)
        return self.bin[o : o + v["byteLength"]]

    def node_matrix(self, i: int) -> np.ndarray:
        parent = {c: k for k, n in enumerate(self.json["nodes"]) for c in n.get("children", [])}
        m = np.eye(4)
        while i is not None:
            n = self.json["nodes"][i]
            x, y, z, w = n.get("rotation", [0, 0, 0, 1])
            from mathutils import Quaternion

            r = np.array(Quaternion((w, x, y, z)).to_matrix())
            t = np.eye(4)
            t[:3, :3] = r * np.array(n.get("scale", [1, 1, 1]))
            t[:3, 3] = n.get("translation", [0, 0, 0])
            m = t @ m
            i = parent.get(i)
        return m


class Soup:
    """Triangle soup: positions, corner normals and UVs of shape (T, 3, k)."""

    def __init__(self, p, n, uv, mat=None):
        self.p, self.n, self.uv = p, n, uv
        self.mat = mat if mat is not None else np.zeros(len(p), int)

    def take(self, sel) -> "Soup":
        return Soup(self.p[sel], self.n[sel], self.uv[sel], self.mat[sel])

    @staticmethod
    def join(items: Sequence["Soup"]) -> "Soup":
        return Soup(*[np.concatenate([getattr(s, k) for s in items]) for k in ("p", "n", "uv", "mat")])


def read_soups(glb: Glb) -> Dict[str, Soup]:
    out = {}
    for i, nd in enumerate(glb.json["nodes"]):
        if "mesh" not in nd:
            continue
        m = glb.node_matrix(i)
        nm = np.linalg.inv(m[:3, :3]).T
        parts = []
        for pr in glb.json["meshes"][nd["mesh"]]["primitives"]:
            idx = glb.accessor(pr["indices"]).astype(int).reshape(-1, 3)
            a = pr["attributes"]
            p = glb.accessor(a["POSITION"]) @ m[:3, :3].T + m[:3, 3]
            n = glb.accessor(a["NORMAL"]) @ nm.T
            n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)
            parts.append(Soup(p[idx], n[idx], glb.accessor(a["TEXCOORD_0"])[idx], np.full(len(idx), pr.get("material", 0))))
        out[nd["name"]] = Soup.join(parts)
    return out


def weld(p: np.ndarray, digits: int = 4) -> Tuple[np.ndarray, np.ndarray]:
    """Unique points and (T, 3) indices of a soup's corners."""
    q = p.reshape(-1, 3)
    _, first, inv = np.unique(np.round(q, digits), axis=0, return_index=True, return_inverse=True)
    return q[first], inv.reshape(-1, 3)


def components(faces: np.ndarray, count: int) -> np.ndarray:
    """Connected-piece label of every triangle."""
    lab = np.arange(count)
    while True:
        low = lab[faces].min(1)
        new = lab.copy()
        for k in range(3):
            np.minimum.at(new, faces[:, k], low)
        new = new[new]
        if (new == lab).all():
            return lab[faces[:, 0]]
        lab = new


def split_pieces(s: Soup) -> List[Soup]:
    """Connected pieces, largest first (ties broken by position, so stable)."""
    v, f = weld(s.p)
    lab = components(f, len(v))
    out = [s.take(lab == l) for l in np.unique(lab)]
    out.sort(key=lambda q: (-len(q.p), *np.round(q.p.reshape(-1, 3).min(0), 3)))
    return out


# --------------------------------------------------------------------------
# BMesh helpers
# --------------------------------------------------------------------------
def to_bmesh(p: np.ndarray) -> bmesh.types.BMesh:
    v, f = weld(p)
    bm = bmesh.new()
    vs = [bm.verts.new(c) for c in v.tolist()]
    for a, b, c in f.tolist():
        if a != b and b != c and a != c:
            try:
                bm.faces.new((vs[a], vs[b], vs[c]))
            except ValueError:
                pass  # Doubled face in the source.
    bm.normal_update()
    return bm


def bm_tris(bm: bmesh.types.BMesh) -> np.ndarray:
    out = []
    for tri in bm.calc_loop_triangles():
        out.append([tuple(l.vert.co) for l in tri])
    return np.array(out, float).reshape(-1, 3, 3)


def bvh_of(p: np.ndarray) -> BVHTree:
    q = p.reshape(-1, 3)
    return BVHTree.FromPolygons(q.tolist(), np.arange(len(q)).reshape(-1, 3).tolist())


def decimate(p: np.ndarray, target: int) -> np.ndarray:
    if len(p) <= target:
        return p
    bm = to_bmesh(p)
    me = bpy.data.meshes.new("dec")
    bm.to_mesh(me)
    n = sum(len(f.verts) - 2 for f in bm.faces)
    bm.free()
    ob = bpy.data.objects.new("dec", me)
    bpy.context.collection.objects.link(ob)
    md = ob.modifiers.new("d", "DECIMATE")
    md.ratio = target / n
    md.use_collapse_triangulate = True
    ev = ob.evaluated_get(bpy.context.evaluated_depsgraph_get())
    bm = bmesh.new()
    bm.from_mesh(ev.to_mesh())
    out = bm_tris(bm)
    bm.free()
    bpy.data.objects.remove(ob)
    bpy.data.meshes.remove(me)
    return out


def simplify(p, n, uv, isl, target: int, shape=None):
    """Decimates a textured soup. Each new face takes its texture from one
    chart of the original, so no face stretches across the atlas. `shape`
    gives other geometry to decimate, still textured from the soup."""
    if shape is None and len(p) <= target:
        return p, n, uv
    out = decimate(p if shape is None else shape, target)
    tree = bvh_of(p)
    fn = face_normals(p)
    charts, normals = {}, {}

    def chart(k):
        if k not in charts:
            ids = np.nonzero(isl == k)[0]
            charts[k] = (ids, bvh_of(p[ids]))
        return charts[k]

    def facing(k):
        if k not in normals:
            normals[k] = fn[isl == k].mean(0)
        return normals[k]

    def reach(sub, tri):
        return sum(sub.find_nearest(Vector(q))[3] for q in tri)

    nn, tt = np.zeros_like(out), np.zeros((len(out), 3, 2))
    for i, (tri, f) in enumerate(zip(out, face_normals(out))):
        c = Vector(tri.mean(0))
        near = [(d - 0.05 * max(0.0, float(fn[t] @ f)), t) for _, _, t, d in tree.find_nearest_range(c, 0.12)]
        t = min(near)[1] if near else tree.find_nearest(c)[2]
        ids, sub = chart(isl[t])
        if reach(sub, tri) > 0.04:
            # The nearest face may sit on a thin rim; prefer the chart that
            # covers the whole new face.
            best = min({isl[u] for _, u in sorted(near)[:40]} | {isl[t]}, key=lambda k: reach(chart(k)[1], tri) - 0.05 * float(facing(k) @ f))
            ids, sub = chart(best)
        for j, q in enumerate(tri):
            hit, _, u, _ = sub.find_nearest(Vector(q))
            u = ids[u]
            w = barycentric(p[u], np.array(hit))
            tt[i, j] = w @ uv[u]
            # Shade with the original's normal unless it belongs to another side.
            v = w @ n[u]
            nn[i, j] = v / max(np.linalg.norm(v), 1e-9) if v @ f > 0.2 else f
    return out, nn, tt


def carve(p: np.ndarray, planes, extra=None) -> Tuple[np.ndarray, np.ndarray]:
    """Splits a surface by an intersection of half-spaces. `planes` are
    (point, normal) with the wanted side along the normal; `extra(centre,
    normal)` can reject faces. Returns (outside, inside) with matching edges."""
    bm = to_bmesh(p)

    def wanted(used):
        out = []
        for f in bm.faces:
            c = f.calc_center_median()
            if all((c - Vector(q)).dot(Vector(n)) > 0 for q, n in used) and (extra is None or extra(c, f.normal)):
                out.append(f)
        return out

    for k in range(len(planes)):
        faces = []
        for f in bm.faces:
            c = f.calc_center_median()
            if extra is not None and not extra(c, f.normal):
                continue
            if all(max((v.co - Vector(q)).dot(Vector(n)) for v in f.verts) > 0 for q, n in planes):
                faces.append(f)
        geom = list({v for f in faces for v in f.verts}) + list({e for f in faces for e in f.edges}) + faces
        q, n = planes[k]
        bmesh.ops.bisect_plane(bm, geom=geom, dist=1e-6, plane_co=q, plane_no=n)
        bm.normal_update()
    inside = set(wanted(planes))
    a, b = [], []
    for tri in bm.calc_loop_triangles():
        (b if tri[0].face in inside else a).append([tuple(l.vert.co) for l in tri])
    bm.free()
    return np.array(a, float).reshape(-1, 3, 3), np.array(b, float).reshape(-1, 3, 3)


def face_normals(p: np.ndarray) -> np.ndarray:
    n = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
    return n / np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 1e-12)


_JOB = None


def _run(span):
    return _JOB(*span)


def parallel(fn, count: int, least: int = 20000):
    """`fn(start, stop)` over 0..count in forked workers, joined in order.
    Only for work that reads numpy arrays and BVH trees, not Blender data."""
    global _JOB
    if count < least or not hasattr(os, "fork"):
        return fn(0, count)
    edges = np.linspace(0, count, WORKERS * 4 + 1).astype(int)
    _JOB = fn
    with multiprocessing.get_context("fork").Pool(WORKERS) as pool:
        return np.concatenate(pool.map(_run, list(zip(edges[:-1], edges[1:])), 1))


WORKERS = max(1, min(8, (os.cpu_count() or 2) - 2))


def fibonacci(n: int) -> np.ndarray:
    i = np.arange(n) + 0.5
    ph, th = np.arccos(1 - 2 * i / n), math.pi * (1 + 5**0.5) * i
    return np.stack([np.cos(th) * np.sin(ph), np.sin(th) * np.sin(ph), np.cos(ph)], 1)


def drop_hidden(p: np.ndarray, blockers: BVHTree, rays: int = 48) -> np.ndarray:
    """Removes faces from which no ray reaches the open air."""
    dirs = fibonacci(rays)
    nrm = face_normals(p)
    keep = np.zeros(len(p), bool)
    for t in range(len(p)):
        for w in ((1 / 3, 1 / 3, 1 / 3), (0.8, 0.1, 0.1), (0.1, 0.8, 0.1), (0.1, 0.1, 0.8)):
            c = w[0] * p[t, 0] + w[1] * p[t, 1] + w[2] * p[t, 2] + nrm[t] * 0.002
            for d in dirs[dirs @ nrm[t] > 0.05]:
                if blockers.ray_cast(Vector(c), Vector(d), 25.0)[0] is None:
                    keep[t] = True
                    break
            if keep[t]:
                break
    return p[keep]


class NormalField:
    """Smooth normals of a detailed surface, looked up at nearby points."""

    def __init__(self, s: Soup):
        self.s = s
        self.tree = bvh_of(s.p)
        self.fn = face_normals(s.p)

    def lookup(self, pts: np.ndarray, facing: Optional[np.ndarray] = None, reach: float = 0.05) -> np.ndarray:
        """Normal at each point; zero where nothing similar is within `reach`."""
        return parallel(lambda a, b: self._lookup(pts[a:b], None if facing is None else facing[a:b], reach), len(pts))

    def _lookup(self, pts, facing, reach):
        out = np.zeros_like(pts)
        for i, q in enumerate(pts):
            _, _, t, d = self.tree.find_nearest(Vector(q), reach)
            if t is None:
                continue
            n = self.at(q, t)
            if facing is not None and float(n @ facing[i]) < 0.35:
                continue
            out[i] = n
        return out

    def at(self, q, t) -> np.ndarray:
        w = barycentric(self.s.p[t], q)
        n = w @ self.s.n[t]
        l = np.linalg.norm(n)
        return n / l if l > 1e-9 else self.fn[t]


def barycentric(tri: np.ndarray, q: np.ndarray) -> np.ndarray:
    a, b, c = tri
    v0, v1, v2 = b - a, c - a, q - a
    d00, d01, d11, d20, d21 = v0 @ v0, v0 @ v1, v1 @ v1, v2 @ v0, v2 @ v1
    den = d00 * d11 - d01 * d01
    if abs(den) < 1e-18:
        return np.array([1.0, 0.0, 0.0])
    v, w = (d11 * d20 - d01 * d21) / den, (d00 * d21 - d01 * d20) / den
    r = np.clip([1 - v - w, v, w], 0, 1)
    return r / r.sum()


def smooth_normals(p: np.ndarray, deg: float = 40.0) -> np.ndarray:
    """Area-weighted corner normals, smoothed below `deg`."""
    fn = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
    unit = fn / np.maximum(np.linalg.norm(fn, axis=1, keepdims=True), 1e-15)
    _, f = weld(p, 5)
    groups: Dict[int, List[int]] = {}
    for t, tri in enumerate(f.tolist()):
        for v in tri:
            groups.setdefault(v, []).append(t)
    lim = math.cos(math.radians(deg))
    out = np.zeros_like(p)
    for t, tri in enumerate(f.tolist()):
        for k, v in enumerate(tri):
            idx = groups[v]
            n = fn[idx][unit[idx] @ unit[t] > lim].sum(0)
            l = np.linalg.norm(n)
            out[t, k] = n / l if l > 1e-15 else unit[t]
    return out


# --------------------------------------------------------------------------
# Unwrapping and packing
# --------------------------------------------------------------------------
def chart_labels(p: np.ndarray, axes: Sequence[Sequence[float]], min_faces: int = 6) -> np.ndarray:
    """Splits a surface into charts by the nearest of `axes`, then merges
    crumbs into a neighbour. Returns an island id per triangle."""
    n = face_normals(p)
    ax = np.array(axes, float)
    ax /= np.linalg.norm(ax, axis=1, keepdims=True)
    lab = np.argmax(n @ ax.T, 1)
    v, f = weld(p)
    edges: Dict[Tuple[int, int], List[int]] = {}
    for t, (a, b, c) in enumerate(f.tolist()):
        for e in ((a, b), (b, c), (c, a)):
            edges.setdefault((min(e), max(e)), []).append(t)
    near: List[List[int]] = [[] for _ in range(len(p))]
    for ts in edges.values():
        for t in ts:
            near[t] += [u for u in ts if u != t]
    area = 0.5 * np.linalg.norm(np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), axis=1)

    def islands():
        isl = np.full(len(p), -1)
        k = 0
        for s in range(len(p)):
            if isl[s] >= 0:
                continue
            isl[s], stack = k, [s]
            while stack:
                t = stack.pop()
                for u in near[t]:
                    if isl[u] < 0 and lab[u] == lab[s]:
                        isl[u] = k
                        stack.append(u)
            k += 1
        return isl, k

    for _ in range(6):
        isl, k = islands()
        size, ar = np.bincount(isl, minlength=k), np.bincount(isl, area, minlength=k)
        changed = False
        for i in np.argsort(ar):
            if size[i] >= min_faces and ar[i] > 0.02:
                continue
            mine = np.nonzero(isl == i)[0]
            votes: Dict[int, int] = {}
            for t in mine:
                for u in near[t]:
                    if isl[u] != i:
                        votes[lab[u]] = votes.get(lab[u], 0) + 1
            if votes:
                best = max(votes, key=votes.get)
                if n[mine].mean(0) @ ax[best] > -0.2 and lab[mine[0]] != best:
                    lab[mine] = best
                    changed = True
        if not changed:
            break
    return islands()[0]


def unwrap(p: np.ndarray, isl: np.ndarray) -> np.ndarray:
    """Low-distortion UVs in metres for each island (islands overlap)."""
    uv = np.zeros((len(p), 3, 2))
    keys = np.round(p.reshape(-1, 3), 5)
    tag = np.concatenate([np.repeat(isl, 3)[:, None].astype(float), keys], 1)
    _, first, inv = np.unique(tag, axis=0, return_index=True, return_inverse=True)
    f = inv.reshape(-1, 3)
    ok = (f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 0] != f[:, 2])
    me = bpy.data.meshes.new("uw")
    me.from_pydata(p.reshape(-1, 3)[first].tolist(), [], f[ok].tolist())
    me.uv_layers.new(name="UVMap")
    ob = bpy.data.objects.new("uw", me)
    bpy.context.collection.objects.link(ob)
    bpy.ops.object.select_all(action="DESELECT")
    bpy.context.view_layer.objects.active = ob
    ob.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.unwrap(method="ANGLE_BASED", margin=0.0)
    bpy.ops.object.mode_set(mode="OBJECT")
    buf = np.empty(len(me.loops) * 2, np.float32)
    me.uv_layers[0].data.foreach_get("uv", buf)
    loops = np.empty(len(me.loops), np.int32)
    me.loops.foreach_get("vertex_index", loops)
    got = buf.reshape(-1, 3, 2)
    order = loops.reshape(-1, 3)
    src = np.nonzero(ok)[0]
    for k, t in enumerate(src):
        for c in range(3):
            uv[t, c] = got[k, list(order[k]).index(f[t, c])]
    bpy.data.objects.remove(ob)
    bpy.data.meshes.remove(me)
    a3 = np.linalg.norm(np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), axis=1)
    e1, e2 = uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]
    a2 = np.abs(e1[:, 0] * e2[:, 1] - e1[:, 1] * e2[:, 0])
    for i in np.unique(isl):
        s = isl == i
        uv[s] *= math.sqrt(a3[s].sum() / max(a2[s].sum(), 1e-12))
    return uv


def pack(uvs: np.ndarray, isl: np.ndarray, margin: float) -> np.ndarray:
    """Packs islands (UVs already scaled relative to each other) into 0..1."""
    q = uvs.reshape(-1, 2)
    tag = np.concatenate([np.repeat(isl, 3)[:, None].astype(float), np.round(q, 6)], 1)
    _, first, inv = np.unique(tag, axis=0, return_index=True, return_inverse=True)
    f = inv.reshape(-1, 3)
    ok = (f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 0] != f[:, 2])
    # Offset islands in depth so that no two share a vertex position.
    z = np.repeat(isl, 3)[first].astype(float)
    pts = np.concatenate([q[first], z[:, None]], 1)
    me = bpy.data.meshes.new("pk")
    me.from_pydata(pts.tolist(), [], f[ok].tolist())
    layer = me.uv_layers.new(name="UVMap")
    loops = np.empty(len(me.loops), np.int32)
    me.loops.foreach_get("vertex_index", loops)
    layer.data.foreach_set("uv", q[first][loops].astype(np.float32).ravel())
    ob = bpy.data.objects.new("pk", me)
    bpy.context.collection.objects.link(ob)
    bpy.ops.object.select_all(action="DESELECT")
    bpy.context.view_layer.objects.active = ob
    ob.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(rotate=True, rotate_method="ANY", scale=True, margin_method="FRACTION", margin=margin, shape_method="CONCAVE")
    bpy.ops.object.mode_set(mode="OBJECT")
    buf = np.empty(len(me.loops) * 2, np.float32)
    me.uv_layers[0].data.foreach_get("uv", buf)
    per_vert = np.zeros((len(pts), 2))
    per_vert[loops] = buf.reshape(-1, 2)
    bpy.data.objects.remove(ob)
    bpy.data.meshes.remove(me)
    return per_vert[inv].reshape(-1, 3, 2)


# --------------------------------------------------------------------------
# Texels
# --------------------------------------------------------------------------
def rasterize(uv: np.ndarray, size: int, grow: float = 0.75) -> Tuple[np.ndarray, np.ndarray]:
    """Triangle index (-1 = empty) and barycentric weights of every texel.
    Row 0 is v = 0. Triangles are grown by `grow` texels to cover borders."""
    owner = np.full((size, size), -1, np.int32)
    bary = np.zeros((size, size, 3), np.float32)
    best = np.full((size, size), -1e9, np.float32)
    px = uv * size - 0.5
    for t in range(len(uv)):
        a, b, c = px[t]
        den = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
        if abs(den) < 1e-9:
            continue
        lo = np.maximum(np.floor(px[t].min(0) - grow).astype(int), 0)
        hi = np.minimum(np.ceil(px[t].max(0) + grow).astype(int), size - 1)
        if (hi < lo).any():
            continue
        x, y = np.meshgrid(np.arange(lo[0], hi[0] + 1), np.arange(lo[1], hi[1] + 1))
        w1 = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / den
        w2 = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / den
        w0 = 1 - w1 - w2
        # Signed distance to each edge in texels.
        la, lb, lc = np.linalg.norm(b - c), np.linalg.norm(c - a), np.linalg.norm(a - b)
        ad = abs(den)
        d = np.minimum(np.minimum(w0 * ad / max(la, 1e-9), w1 * ad / max(lb, 1e-9)), w2 * ad / max(lc, 1e-9))
        sl = (slice(lo[1], hi[1] + 1), slice(lo[0], hi[0] + 1))
        hit = (d > -grow) & (np.minimum(d, 0) > best[sl])
        best[sl][hit] = np.minimum(d, 0)[hit]
        owner[sl][hit] = t
        w = np.stack([w0, w1, w2], -1)
        bary[sl][hit] = w[hit]
    return owner, bary


def bleed(img: np.ndarray, mask: np.ndarray, steps: int) -> np.ndarray:
    """Grows texels outward over empty space so mip levels do not mix in black."""
    img, mask = img.astype(np.float32).copy(), mask.copy()
    for _ in range(steps):
        acc = np.zeros_like(img)
        cnt = np.zeros(mask.shape, np.float32)
        for dy, dx in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            m = np.roll(mask, (dy, dx), (0, 1))
            acc += np.roll(img, (dy, dx), (0, 1)) * m[..., None]
            cnt += m
        new = ~mask & (cnt > 0)
        if not new.any():
            break
        img[new] = acc[new] / cnt[new][:, None]
        mask |= new
    img[~mask] = img[mask].mean(0)
    return img


def value_noise(p: np.ndarray, seed: int = 0) -> np.ndarray:
    """Smooth 3D noise in 0..1 at points (N, 3)."""
    i = np.floor(p).astype(np.int64)
    f = p - i
    f = f * f * (3 - 2 * f)

    def h(dx, dy, dz):
        n = (i[:, 0] + dx) * 73856093 ^ (i[:, 1] + dy) * 19349663 ^ (i[:, 2] + dz) * 83492791 ^ (seed * 2654435761)
        n = (n ^ (n >> 13)) * 1274126177 & 0xFFFFFFFF
        return ((n ^ (n >> 16)) & 0xFFFF) / 65535.0

    def lerp(a, b, t):
        return a + (b - a) * t

    x0 = lerp(lerp(h(0, 0, 0), h(1, 0, 0), f[:, 0]), lerp(h(0, 1, 0), h(1, 1, 0), f[:, 0]), f[:, 1])
    x1 = lerp(lerp(h(0, 0, 1), h(1, 0, 1), f[:, 0]), lerp(h(0, 1, 1), h(1, 1, 1), f[:, 0]), f[:, 1])
    return lerp(x0, x1, f[:, 2])


def bake_ao(p: np.ndarray, uv: np.ndarray, extra: np.ndarray, size: int, samples: int, distance: float) -> np.ndarray:
    """Cycles occlusion of `p` (with `extra` as further blockers), row 0 = v 0."""
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.device = "CPU"
    sc.cycles.samples = samples
    sc.cycles.use_adaptive_sampling = False
    world = bpy.data.worlds.new("ao")
    sc.world = world
    world.light_settings.distance = distance

    def make(name, tris):
        me = bpy.data.meshes.new(name)
        me.from_pydata(tris.reshape(-1, 3).tolist(), [], np.arange(len(tris) * 3).reshape(-1, 3).tolist())
        ob = bpy.data.objects.new(name, me)
        sc.collection.objects.link(ob)
        return ob

    ob = make("bake", p)
    layer = ob.data.uv_layers.new(name="UVMap")
    flip = uv.copy()
    flip[..., 1] = 1 - flip[..., 1]
    layer.data.foreach_set("uv", flip.astype(np.float32).ravel())
    other = make("extra", extra) if len(extra) else None
    img = bpy.data.images.new("ao", size, size, alpha=False, float_buffer=True)
    img.colorspace_settings.name = "Non-Color"
    mat = bpy.data.materials.new("ao")
    mat.use_nodes = True
    node = mat.node_tree.nodes.new("ShaderNodeTexImage")
    node.image = img
    mat.node_tree.nodes.active = node
    ob.data.materials.append(mat)
    bpy.ops.object.select_all(action="DESELECT")
    ob.select_set(True)
    bpy.context.view_layer.objects.active = ob
    bpy.ops.object.bake(type="AO", margin=8, use_clear=True)
    buf = np.empty(size * size * 4, np.float32)
    img.pixels.foreach_get(buf)
    bpy.data.objects.remove(ob)
    if other:
        bpy.data.objects.remove(other)
    return buf.reshape(size, size, 4)[::-1, :, 0].copy()


# --------------------------------------------------------------------------
# Writing GLB
# --------------------------------------------------------------------------
def quat_of(m: np.ndarray) -> List[float]:
    q = Matrix(m[:3, :3].tolist()).to_quaternion().normalized()
    return [q.x, q.y, q.z, q.w]


class GlbWriter:
    def __init__(self, generator: str):
        self.bin = bytearray()
        self.j = {
            "asset": {"version": "2.0", "generator": generator},
            "scene": 0,
            "scenes": [{"name": "Scene", "nodes": []}],
            "nodes": [], "meshes": [], "materials": [], "textures": [], "images": [],
            "samplers": [{"magFilter": 9729, "minFilter": 9987}],
            "accessors": [], "bufferViews": [],
        }

    def view(self, data: bytes, target: Optional[int] = None) -> int:
        while len(self.bin) % 4:
            self.bin.append(0)
        v = {"buffer": 0, "byteOffset": len(self.bin), "byteLength": len(data)}
        if target:
            v["target"] = target
        self.bin += data
        self.j["bufferViews"].append(v)
        return len(self.j["bufferViews"]) - 1

    def image(self, name: str, png: bytes) -> int:
        """Adds an image and its texture; returns the texture index."""
        self.j["images"].append({"name": name, "mimeType": "image/png", "bufferView": self.view(png)})
        self.j["textures"].append({"sampler": 0, "source": len(self.j["images"]) - 1})
        return len(self.j["textures"]) - 1

    def accessor(self, a: np.ndarray, kind: str, target: int, bounds: bool = False) -> int:
        comp = 5126 if a.dtype == np.float32 else 5125
        acc = {"bufferView": self.view(a.tobytes(), target), "componentType": comp, "count": len(a), "type": kind}
        if bounds:
            acc["min"], acc["max"] = a.min(0).tolist(), a.max(0).tolist()
        self.j["accessors"].append(acc)
        return len(self.j["accessors"]) - 1

    def mesh(self, name: str, prims, extras=None) -> int:
        """`prims`: (material index, positions, normals, uvs) triangle soups."""
        out = []
        for mat, p, n, uv in prims:
            row = np.concatenate([p.reshape(-1, 3), n.reshape(-1, 3), uv.reshape(-1, 2)], 1).astype(np.float32)
            row[:, :3] = np.round(row[:, :3], 5)
            row[:, 3:6] = np.round(row[:, 3:6], 3)
            row[:, 6:] = np.round(row[:, 6:], 6)
            uniq, inv = np.unique(row, axis=0, return_inverse=True)
            nn = uniq[:, 3:6]
            nn /= np.maximum(np.linalg.norm(nn, axis=1, keepdims=True), 1e-9)
            out.append({
                "attributes": {
                    "POSITION": self.accessor(uniq[:, :3].copy(), "VEC3", 34962, True),
                    "NORMAL": self.accessor(nn.copy(), "VEC3", 34962),
                    "TEXCOORD_0": self.accessor(uniq[:, 6:].copy(), "VEC2", 34962),
                },
                "indices": self.accessor(inv.astype(np.uint32).ravel(), "SCALAR", 34963),
                "material": mat,
            })
        m = {"name": name, "primitives": out}
        if extras:
            m["extras"] = extras
        self.j["meshes"].append(m)
        return len(self.j["meshes"]) - 1

    def node(self, name: str, local: np.ndarray, mesh: Optional[int] = None) -> int:
        n = {"name": name, "translation": [round(float(v), 6) for v in local[:3, 3]], "rotation": quat_of(local)}
        if mesh is not None:
            n["mesh"] = mesh
        self.j["nodes"].append(n)
        return len(self.j["nodes"]) - 1

    def save(self, path: str) -> None:
        j = {k: v for k, v in self.j.items() if v != []}
        j["buffers"] = [{"byteLength": len(self.bin)}]
        while len(self.bin) % 4:
            self.bin.append(0)
        text = json.dumps(j, separators=(",", ":")).encode()
        text += b" " * (-len(text) % 4)
        with open(path, "wb") as f:
            f.write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(self.bin)))
            f.write(struct.pack("<I4s", len(text), b"JSON") + text)
            f.write(struct.pack("<I4s", len(self.bin), b"BIN\0") + bytes(self.bin))
