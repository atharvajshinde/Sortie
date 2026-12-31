"""The two models of `escape.py` that others made: a helmet with its mask, and an ejection seat. Both are CC-BY 4.0 and
listed in `assets/CREDITS.md`. They are downloaded by hand into `assets/raw/escape/` as `helmet.glb` and `seat.glb`."""

from __future__ import annotations

import io
import json
import struct
from pathlib import Path

import bpy
import numpy as np
from PIL import Image
from scipy.sparse import coo_matrix
from scipy.sparse.csgraph import connected_components

import people_kit as pk
from people_kit import V, Mesh, unit

RAW = Path(__file__).resolve().parents[2] / "assets/raw/escape"
KIND = {5121: "u1", 5123: "<u2", 5125: "<u4", 5126: "<f4"}
WIDE = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def read_glb(path: Path):
    """The description and the data of a .glb."""
    if not path.exists():
        raise SystemExit(f"{path} is missing: download it from the page in assets/CREDITS.md")
    raw = path.read_bytes()
    n = struct.unpack_from("<I", raw, 12)[0]
    return json.loads(raw[20:20 + n]), raw[28 + n:]


def accessor(doc, data, i):
    a = doc["accessors"][i]
    view = doc["bufferViews"][a["bufferView"]]
    kind, wide = np.dtype(KIND[a["componentType"]]), WIDE[a["type"]]
    step = view.get("byteStride", 0) or kind.itemsize * wide
    at = view.get("byteOffset", 0) + a.get("byteOffset", 0)
    out = np.ndarray((a["count"], wide), kind, data, at, (step, kind.itemsize))
    return out.astype(np.int64 if kind.kind == "u" else float)


def matrix(node):
    if "matrix" in node:
        return np.array(node["matrix"], float).reshape(4, 4).T
    m = np.eye(4)
    x, y, z, w = node.get("rotation", (0, 0, 0, 1))
    m[:3, :3] = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)], [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                          [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]) * np.array(node.get("scale", (1, 1, 1)))
    m[:3, 3] = node.get("translation", (0, 0, 0))
    return m


def pieces(path: Path) -> list[Mesh]:
    """Every piece of the model in its own metres, in the order of the file. `c` holds the place in its picture."""
    doc, data = read_glb(path)
    out = []

    def visit(i, m):
        node = doc["nodes"][i]
        m = m @ matrix(node)
        for q in doc["meshes"][node["mesh"]]["primitives"] if "mesh" in node else []:
            p = accessor(doc, data, q["attributes"]["POSITION"])
            t = accessor(doc, data, q["indices"]).reshape(-1, 3)
            c = np.zeros_like(p)
            if "TEXCOORD_0" in q["attributes"]:
                c[:, :2] = accessor(doc, data, q["attributes"]["TEXCOORD_0"])
            out.append(Mesh(p @ m[:3, :3].T + m[:3, 3], t, c))
        for k in node.get("children", []):
            visit(k, m)

    for i in doc["scenes"][doc.get("scene", 0)]["nodes"]:
        visit(i, np.eye(4))
    return out


def picture(path: Path, role: str) -> np.ndarray:
    """A picture of the first material: `baseColorTexture`, `metallicRoughnessTexture`."""
    doc, data = read_glb(path)
    tex = doc["materials"][0]["pbrMetallicRoughness"][role]["index"]
    view = doc["bufferViews"][doc["images"][doc["textures"][tex]["source"]]["bufferView"]]
    at = view.get("byteOffset", 0)
    return np.asarray(Image.open(io.BytesIO(data[at:at + view["byteLength"]])).convert("RGB")).astype(np.float32)


def sampled(img, uv, texel=1.0):
    """The picture at `uv`, smoothly between its texels."""
    h, w = img.shape[:2]
    x, y = np.mod(uv[:, 0], 1) * w - 0.5, np.mod(uv[:, 1], 1) * h - 0.5
    x0, y0 = np.floor(x).astype(int), np.floor(y).astype(int)
    fx, fy = (x - x0)[:, None], (y - y0)[:, None]
    at = lambda i, j: img[np.mod(y0 + j, h), np.mod(x0 + i, w)]  # noqa: E731
    return (at(0, 0) * (1 - fx) + at(1, 0) * fx) * (1 - fy) + (at(0, 1) * (1 - fx) + at(1, 1) * fx) * fy


def groups(m: Mesh) -> np.ndarray:
    """The connected piece of each triangle. Vertices in one place count as one."""
    _, same = np.unique(np.round(m.p * 2e4).astype(np.int64), axis=0, return_inverse=True)
    t = same.ravel()[m.t]
    n = t.max() + 1
    links = coo_matrix((np.ones(2 * len(t)), (np.r_[t[:, 0], t[:, 1]], np.r_[t[:, 1], t[:, 2]])), (n, n))
    return connected_components(links, False)[1][t[:, 0]]


def only(m: Mesh, keep) -> Mesh:
    return Mesh(m.p, m.t[keep], m.c, m.w).tidy()


def fewer(m: Mesh, count: int, block=0.0, close=0.0) -> Mesh:
    """At most about `count` triangles, before the piece has a place in the atlas. With `block` it first becomes one
    closed skin made of cubes of that size, for a shape that is only seen from far away."""
    m = pk.weld(m)
    ob = pk.to_blender("fewer", m, uv=False)
    n = len(m.t)
    if close:
        # The seat is made of patches with hairline gaps between them, at which nothing could be simplified.
        joined = ob.modifiers.new("joined", "WELD")
        joined.merge_threshold = close
    if block:
        skin = ob.modifiers.new("skin", "REMESH")
        skin.mode, skin.voxel_size = "VOXEL", block
        n = 2 * len(ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh().polygons)
    mod = ob.modifiers.new("fewer", "DECIMATE")
    mod.use_collapse_triangulate = True
    mod.ratio = min(1.0, count / n)
    me = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
    me.calc_loop_triangles()
    out = Mesh([v.co[:] for v in me.vertices], [l.vertices[:] for l in me.loop_triangles])
    pk.drop(ob)
    return out


# Middle of the helmet across, and decimetres of the head in one of its units. ESTIMATED: the smallest at which the
# skull does not show through.
MIDDLE, SCALE, UP, FORWARD = 0.155, 1.95, 7.03, 1.13


def on_head(p):
    return np.stack([(p[:, 0] - MIDDLE) * SCALE, p[:, 1] * SCALE + UP, p[:, 2] * SCALE + FORWARD], 1)


# Where the hose leaves the mask, decimetres of the head.
OUTLET = on_head(V(0.165, -0.300, 0.545)[None])[0]


def helmet() -> Mesh:
    """Helmet, visor and mask in decimetres of the head, without the loose hose, cable and strap."""
    m = pk.join(pieces(RAW / "helmet.glb"))
    mid = m.p[m.t].mean(1)
    x, y, z = mid.T
    # The lower edge of what stays, from the back of the neck to the front of the mask.
    edge = np.interp(z, [-0.95, -0.20, 0.05, 0.25, 0.50, 0.62], [-0.20, -0.27, -0.385, -0.405, -0.325, -0.290])
    strap = (x < -0.36) & (y < -0.16)
    m = only(m, (y > edge) & (x > -0.56) & (z < 0.70) & ~strap)
    g = groups(m)
    size = np.bincount(g)
    m = only(m, size[g] > 0.01 * size.sum())
    # Its own layout of the picture, per corner, so that vertices at its seams can be one.
    place = m.c[m.t][:, :, :2]
    whole = pk.weld(Mesh(on_head(m.p), m.t))
    assert len(whole.t) == len(place)
    whole.uv, whole.place = place * (1, -1), place
    return whole


# What the pieces of the seat are, by their number in the file: paint, and triangles kept for the atlas.
SEAT = {0: ("cushion", 6000), 1: ("wellmetal", 3600), 2: ("boxgrey", 3600), 3: ("darkmetal", 2200), 4: ("stripes", 2400), 5: ("steel", 4200), 6: ("seatmetal", 13000),
        7: ("bottle", 3400), 8: ("steel", 2600), 9: ("webbing", 2200), 10: ("webbing", 3600), 11: ("steel", 900), 12: ("darkmetal", 1800), 13: ("rubber", 1400), 22: ("darkmetal", 1500)}
# The pilot's hips in the model.
HIPS = V(3.965, 0.188, 0.0)


def facing_out(things: list[tuple[str, Mesh]]) -> list[tuple[str, Mesh]]:
    """Turns every patch whose front looks into the seat. The side from which more can be seen is the front."""
    from mathutils.bvhtree import BVHTree

    whole = pk.join([m for _, m in things])
    tree = BVHTree.FromPolygons(whole.p.tolist(), whole.t.tolist())
    rng = np.random.default_rng(7)
    for _, m in things:
        g = groups(m)
        n = np.cross(m.p[m.t[:, 1]] - m.p[m.t[:, 0]], m.p[m.t[:, 2]] - m.p[m.t[:, 0]])
        area, mid = np.linalg.norm(n, axis=1), m.p[m.t].mean(1)
        n = unit(n)
        for k in np.unique(g):
            ids = np.flatnonzero(g == k)
            if area[ids].sum() <= 0:
                continue
            seen = 0.0
            for i in rng.choice(ids, 60, p=area[ids] / area[ids].sum()):
                for side in (1, -1):
                    d = unit(n[i] * side + 0.9 * unit(rng.normal(size=(6, 3))))
                    far = [tree.ray_cast((mid[i] + n[i] * side * 0.0006).tolist(), q.tolist(), 1.0)[3] for q in d]
                    seen += side * sum(1.0 if h is None else h for h in far)
            if seen < 0:
                m.t[ids] = m.t[ids][:, ::-1]
    return things


def seat() -> list[tuple[str, Mesh]]:
    """The pieces of the seat with their paint, metres about the pilot's hips, forward along +Z."""
    out = []
    for i, m in enumerate(pieces(RAW / "seat.glb")):
        # The rest are eight nuts of 2 cm with 82,000 triangles.
        if i in SEAT:
            middle = -0.064
            m = Mesh(np.stack([-(m.p[:, 2] - middle), m.p[:, 1] - HIPS[1], m.p[:, 0] - HIPS[0]], 1), m.t)
            mat, count = SEAT[i]
            # More than this would eat the handle and the caps of the booms.
            close = 0.0006 if mat in ("seatmetal", "cushion", "wellmetal", "boxgrey", "steel") else 0.0001
            out.append((mat, fewer(m, count, close=close)))
    return facing_out(out)
