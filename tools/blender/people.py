#!/usr/bin/env python3
"""Builds the six people of the airbase: `data/people/` (headless Blender 5.x, or `bpy` from PyPI with Python 3.13).

Bodies, joints and weights come from the CC0 MakeHuman base mesh (`fetch_assets.py`). Clothes, equipment and all
pictures are original and made here: `people_body.py` shapes the bodies and drops cloth on them, `people_gear.py`
adds pockets, boots, headgear and equipment, and `people_paint.py` paints. Skin under clothes is cut away before
anything is written.

Output: `people.glb` with every person at three levels of detail and two joints per vertex, one colour picture per
quality (alpha 0 marks what glows), and for High one more picture: normal in red and green, roughness in blue,
occlusion in alpha. `crates/sortie-render/src/people.rs` reads them; joint names must match there.

ESTIMATED: body measurements, colours and sizes of the equipment.

Usage:
  python3.13 tools/blender/people.py --out-dir data/people [--preview] [--again]
  blender --background --python tools/blender/people.py -- --out-dir data/people
"""

from __future__ import annotations

import argparse
import math
import os
import pickle
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import bpy
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))
import people_body as pb
import people_gear as pg
import people_kit as pk
import people_paint as pp

WORK = Path(__file__).resolve().parents[2] / "assets/prepared/people"
HIGH_PX, POTATO_PX = 2048, 1024


def person(k: int, again: bool) -> None:
    """Shapes, clothes and unwraps one person into the work directory."""
    base, look = pk.Base(), pb.LOOKS[k]
    body = pb.Body(base, look)
    f = WORK / f"{look.name}_cloth.npz"
    if again or not f.exists():
        m = pb.cloth(body)
        np.savez(f, p=m.p, t=m.t, c=m.c, w=m.w)
    z = np.load(f)
    pk.clear()
    parts = pg.dress(base, look, body, pb.bending(pk.Mesh(z["p"], z["t"], z["c"], z["w"])))
    with (WORK / f"{look.name}.pkl").open("wb") as out:
        pickle.dump((parts, body.joints), out)


# Each needs up to 1 GB. Six together ran a PC with 16 GB out of memory beside other work.
AT_ONCE = 3


def one_process_each(jobs: list[list[str]]) -> None:
    """Runs this script once per person, `AT_ONCE` at a time: the cloth solver and the painting use one core."""
    env = {**os.environ, "OMP_NUM_THREADS": "1", "OPENBLAS_NUM_THREADS": "1"}
    # Inside Blender `sys.executable` is its Python, which has no `bpy`.
    blender = bpy.app.binary_path
    run = [blender, "--background", "--python-exit-code", "1", "--python", __file__, "--"] if blender else [sys.executable, __file__]
    one = lambda j: subprocess.run([*run, *j], env=env, stdout=subprocess.DEVNULL).returncode  # noqa: E731
    with ThreadPoolExecutor(AT_ONCE) as pool:
        if any(list(pool.map(one, jobs))):
            raise SystemExit("a person failed")


def all_people(again: bool, only: list[int]) -> dict:
    one_process_each([["--person", str(k), *(["--again"] if again else [])] for k in only])
    return {l.name: pickle.loads((WORK / f"{l.name}.pkl").read_bytes()) for l in pb.LOOKS}


def pack(people: dict, shape: str) -> None:
    """Gives every part its place in the one atlas. Parts that share a picture get the same place."""
    first, order = {}, []
    for name, (parts, _) in people.items():
        for i, p in enumerate(parts):
            key = p.share or f"{name} {i}"
            if key not in first:
                first[key] = p
                order.append(p)
    for p in order:
        # Some parts were flattened in other units than metres.
        pk.metric(p.mesh)
    whole = pk.join([pk.Mesh(p.mesh.p, p.mesh.t, uv=p.mesh.uv * p.density + 3.0 * i) for i, p in enumerate(order)])
    pk.clear()
    ob = pk.to_blender("atlas", whole)
    pk.edit(ob)
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(rotate=True, scale=True, margin_method="FRACTION", margin=0.0012, shape_method=shape)
    bpy.ops.object.mode_set(mode="OBJECT")
    uv = pk.read_uv(ob.data)
    pk.drop(ob)
    sign = lambda q: np.sign(np.sum((q[:, 1, 0] - q[:, 0, 0]) * (q[:, 2, 1] - q[:, 0, 1]) - (q[:, 1, 1] - q[:, 0, 1]) * (q[:, 2, 0] - q[:, 0, 0])))  # noqa: E731
    at, turned = 0, {}
    for p in order:
        n = len(p.mesh.t)
        turned[id(p)] = sign(p.mesh.uv)
        p.packed = uv[at:at + n]
        at += n
    for name, (parts, _) in people.items():
        for i, p in enumerate(parts):
            q = first[p.share or f"{name} {i}"]
            assert len(q.packed) == len(p.mesh.t), p.name
            p.fresh = p is q
            flip = p is not q and sign(p.mesh.uv) != turned[id(q)]
            p.next = q.packed[:, ::-1] if flip else q.packed
    for parts, _ in people.values():
        for p in parts:
            p.mesh.uv = p.next


def occlusion(parts, px, size):
    """Sky light that reaches each texel of one person, 0 to 1, by Cycles."""
    pk.clear()
    m = pk.join([pk.Mesh(p.mesh.p @ np.array([[1, 0, 0], [0, 0, 1], [0, -1, 0]]), p.mesh.t, uv=p.mesh.uv) for p in parts])
    # Two parts may share texels, so only those with their own are baked, but all of them cast shade.
    ob = pk.to_blender("ao", m)
    ob.data.shade_smooth()
    own = np.concatenate([np.full(len(p.mesh.t), p.fresh) for p in parts])
    img = bpy.data.images.new("ao", px, px, float_buffer=True, is_data=True)
    skip = bpy.data.images.new("skip", 8, 8)
    for i in (img, skip):
        mat = bpy.data.materials.new("m")
        mat.use_nodes = True
        node = mat.node_tree.nodes.new("ShaderNodeTexImage")
        node.image = i
        mat.node_tree.nodes.active = node
        ob.data.materials.append(mat)
    ob.data.polygons.foreach_set("material_index", (~own).astype(np.int32))
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 24
    scene.render.threads_mode, scene.render.threads = "FIXED", 2
    scene.world = bpy.data.worlds.new("w")
    scene.world.light_settings.distance = 0.22
    bpy.ops.object.select_all(action="DESELECT")
    ob.select_set(True)
    bpy.context.view_layer.objects.active = ob
    bpy.ops.object.bake(type="AO", margin=2)
    got = np.empty(px * px * 4, np.float32)
    img.pixels.foreach_get(got)
    # Enlarged smoothly from texels that are covered; whole blocks would show as steps on a face.
    own = own[:, None, None] & np.ones((1, 3, 1), bool)
    uv = pk.join([pk.Mesh(p.mesh.p, p.mesh.t, uv=p.mesh.uv) for p in parts]).uv
    _, cover = pk.raster(uv[own[:, 0, 0]], np.zeros((int(own[:, 0, 0].sum()), 3, 1)), px)
    got = pk.spread(got.reshape(px, px, 4)[::-1, :, :1], cover >= 0, 3)[..., 0]
    img = Image.fromarray(got.astype(np.float32), "F").resize((size, size), Image.BILINEAR)
    return np.asarray(img)


def paint_person(k: int, px: int) -> None:
    """Paints the texels of one person, for `pictures`."""
    base, look = pk.Base(), pb.LOOKS[k]
    lips = pp.prepare(base)
    from mathutils.kdtree import KDTree

    tree = KDTree(13380)
    for i, q in enumerate(base.v[:13380]):
        tree.insert(q.tolist(), i)
    tree.balance()
    parts = pickle.loads((WORK / f"{look.name}_packed.pkl").read_bytes())
    lows = pickle.loads((WORK / f"{look.name}_levels.pkl").read_bytes())[0]
    ao = occlusion(parts, px // 2, px)
    out = []
    for p, low in zip(parts, lows):
        if not p.fresh:
            continue
        m = p.mesh
        ridge = ((m.p - pk.relax(m.p, m.t, 14)) * m.normals()).sum(1)
        extra = np.zeros(len(m.p))
        if p.mat == "skin":
            near = [tree.find_n(q.tolist(), 3) for q in m.c]
            k = np.array([[1 / (h[2] + 1e-4) for h in n] for n in near])
            extra = (np.array([[lips[h[1]] for h in n] for n in near]) * k).sum(1) / k.sum(1)
        layers = np.concatenate([m.p, m.normals(), m.c, m.w, ridge[:, None], extra[:, None]], 1)[m.t]
        if getattr(m, "crisp", False):
            layers[:, :, 3:6] = pk.crisp(m)
        if getattr(m, "place", None) is not None:
            layers[:, :, 6:8] = m.place
        got, cover = pk.raster(m.uv, layers, px)
        # The frame of the mesh that is drawn, by which the shader turns the normal back.
        frame = drawn_frame(low)
        fr, fcover = pk.raster(low.uv, frame, px, wide=2.0)
        rows, cols = np.nonzero(cover >= 0)
        g, f = got[rows, cols].astype(float), fr[rows, cols].astype(float)
        j = len(pk.JOINTS)
        a, b, c = (m.p[m.t[:, i]] for i in range(3))
        solid = 0.5 * np.linalg.norm(np.cross(b - a, c - a), axis=1).sum()
        texel = math.sqrt(solid / max(len(rows), 1))
        t = pp.Texels(g[:, 0:3], pk.unit(g[:, 3:6]), g[:, 6:9], g[:, 9:9 + j], g[:, 9 + j], g[:, 10 + j], texel, look)
        col, rough, h, glow = pp.paint(p.mat, t)
        q = turned_back(t.n, f, fcover[rows, cols] >= 0)
        height = np.full((px, px), np.nan, np.float32)
        height[rows, cols] = h
        for k, axis in ((0, 1), (1, 0)):
            d = (np.roll(height, -1, axis) - np.roll(height, 1, axis))[rows, cols] / (2 * texel)
            q[:, k] -= np.clip(np.nan_to_num(d), -0.7, 0.7)
        q = pk.unit(q)
        shade = ao[rows, cols]
        if p.mat == "eye":
            shade = np.maximum(shade, 0.8)
        elif p.name == "cloth":
            # What the pockets cover shows only where they are left out: with their outline, and without their shade.
            for d in pg.left_out(t.c, t.w, look.outfit):
                shade = np.where(d > -0.004, np.maximum(shade, 0.80), shade)
                col = col * (1 - 0.40 * np.exp(-((d / max(0.0025, 0.7 * texel)) ** 2)))[:, None]
            shade = 0.18 + 0.82 * shade
        elif p.mat == "skin":
            # Light goes some way into skin, and the collar's shade must not end in a line.
            shade = 0.30 + 0.70 * shade
        elif getattr(m, "crisp", False):
            # Bare metal passes light on.
            shade = 0.34 + 0.66 * shade
        else:
            shade = 0.18 + 0.82 * shade
        fine = np.stack([q[:, 0] * 0.5 + 0.5, q[:, 1] * 0.5 + 0.5, rough, np.clip(shade, 0.12, 1)], 1)
        isle, d, e = pk.islands(m), m.uv[:, 1] - m.uv[:, 0], m.uv[:, 2] - m.uv[:, 0]
        size = np.bincount(isle, np.abs(d[:, 0] * e[:, 1] - d[:, 1] * e[:, 0]))[isle][cover[rows, cols]]
        out.append(np.concatenate([rows[:, None], cols[:, None], col / 255, 1 - glow[:, None], fine, size[:, None]], 1).astype(np.float32))
    np.save(WORK / f"{look.name}_paint.npy", np.concatenate(out))


def thin_person(k: int) -> None:
    """The three levels of one person, for `levels_of_all`."""
    name = pb.LOOKS[k].name
    parts = pickle.loads((WORK / f"{name}_packed.pkl").read_bytes())
    pk.clear()
    levels = [[None if not p.count[lv] else pk.tinted(p.low, p.mesh) if lv == 2 and p.low else pk.thin(p.mesh, p.count[lv], p.keep) for p in parts] for lv in range(3)]
    levels = [[pk.edged(m) if m is not None and getattr(p.mesh, "crisp", False) else m for p, m in zip(parts, lv)] for lv in levels]
    (WORK / f"{name}_levels.pkl").write_bytes(pickle.dumps(levels))


def levels_of_all(people: dict) -> list[dict]:
    for name, (parts, _) in people.items():
        (WORK / f"{name}_packed.pkl").write_bytes(pickle.dumps(parts))
    one_process_each([["--thin", str(k)] for k in range(len(pb.LOOKS))])
    got = {n: pickle.loads((WORK / f"{n}_levels.pkl").read_bytes()) for n in people}
    return [{n: got[n][lv] for n in people} for lv in range(3)]


def pictures(people: dict, px: int):
    """Paints the atlas. Returns colour with glow, and normal, roughness and occlusion."""
    one_process_each([["--paint", str(k), str(px)] for k in range(len(pb.LOOKS))])
    colour = np.zeros((px, px, 4), np.float32)
    detail = np.zeros((px, px, 4), np.float32)
    detail[..., :3], detail[..., 3] = (0.5, 0.5, 0.9), 1.0
    known = np.zeros((px, px), bool)
    # The packer sometimes lays a crumb of an island on a large one. The large one is what people see.
    rank = np.full((px, px), -1.0, np.float32)
    for name in people:
        a = np.load(WORK / f"{name}_paint.npy")
        a = a[np.argsort(a[:, 10], kind="stable")]
        a = a[a[:, 10] > rank[a[:, 0].astype(int), a[:, 1].astype(int)]]
        rows, cols = a[:, 0].astype(int), a[:, 1].astype(int)
        rank[rows, cols] = a[:, 10]
        colour[rows, cols], detail[rows, cols], known[rows, cols] = a[:, 2:6], a[:, 6:10], True
    print(f"[people] atlas filled to {100 * known.mean():.0f}%", flush=True)
    return pk.spread(colour, known, 10), pk.spread(detail, known, 10), known


def drawn_frame(low: pk.Mesh):
    """Per triangle corner: normal, and the directions in which u and v (down) grow, as `people.frag` finds them."""
    p, uv = low.p[low.t], low.uv * (1, -1)
    e1, e2 = p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]
    n = np.cross(e1, e2)
    n2 = np.maximum((n * n).sum(1, keepdims=True), 1e-24)
    a, b = np.cross(e2, n) / n2, np.cross(n, e1) / n2
    d1, d2 = uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]
    gu, gv = a * d1[:, :1] + b * d2[:, :1], a * d1[:, 1:] + b * d2[:, 1:]
    k = np.maximum(np.maximum(np.linalg.norm(gu, axis=1), np.linalg.norm(gv, axis=1)), 1e-12)[:, None]
    flat = np.concatenate([gu / k, gv / k], 1)
    return np.concatenate([low.normals()[low.t], np.repeat(flat[:, None], 3, 1)], 2)


def turned_back(n, f, ok):
    """Normal `n` in the drawn frame `f`."""
    low = pk.unit(f[:, :3])
    m = np.stack([f[:, 3:6], f[:, 6:9], low], 2)
    ok = ok & (np.abs(np.linalg.det(m)) > 0.05)
    out = np.tile(np.array([0.0, 0.0, 1.0]), (len(n), 1))
    out[ok] = np.linalg.solve(m[ok], n[ok][..., None])[..., 0]
    out = pk.unit(out)
    # A folded triangle may look the other way. Lean at most 65 degrees.
    flat = np.linalg.norm(out[:, :2], axis=1)
    k = np.minimum(1.0, 0.9 / np.maximum(flat, 1e-9))
    k = np.where(out[:, 2] < 0.05, 0.0, k)
    out[:, :2] *= k[:, None]
    out[:, 2] = np.sqrt(np.maximum(1 - (out[:, :2] ** 2).sum(1), 0))
    return out


def potato_picture(colour, detail):
    """Half size, with the shade and a hint of the folds in the colour, since Potato has only this picture."""
    lin = lambda a: np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)  # noqa: E731
    c = lin(colour[..., :3])
    ao = detail[..., 3]
    nx, ny = detail[..., 0] * 2 - 1, detail[..., 1] * 2 - 1
    fold = 1.0 - 0.75 * np.minimum(nx**2 + ny**2, 0.6)
    keep = colour[..., 3]
    c = c * (1 - keep + keep * (0.35 + 0.65 * ao) * fold)[..., None]
    a = np.concatenate([c, colour[..., 3:]], 2)
    a = 0.25 * (a[0::2, 0::2] + a[1::2, 0::2] + a[0::2, 1::2] + a[1::2, 1::2])
    a[..., :3] = np.where(a[..., :3] <= 0.0031308, a[..., :3] * 12.92, 1.055 * np.maximum(a[..., :3], 1e-9) ** (1 / 2.4) - 0.055)
    return a


def save(path: Path, a) -> None:
    Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA").save(path, optimize=True)
    print(f"[people] {path.name}: {a.shape[1]} px, {path.stat().st_size // 1024} KB", flush=True)


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:]
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out-dir", type=Path)
    ap.add_argument("--preview", action="store_true", help="half-size pictures")
    ap.add_argument("--again", action="store_true", help="solve the cloth again instead of using the last result")
    ap.add_argument("--only", type=int, nargs="*", help="rebuild only these people; the others come from the last run")
    ap.add_argument("--person", type=int, help=argparse.SUPPRESS)
    ap.add_argument("--meshes", action="store_true", help="no pictures: quick, for tests of weights and poses")
    ap.add_argument("--thin", type=int, help=argparse.SUPPRESS)
    ap.add_argument("--paint", type=int, nargs=2, help=argparse.SUPPRESS)
    a = ap.parse_args(argv)
    WORK.mkdir(parents=True, exist_ok=True)
    if a.person is not None:
        return person(a.person, a.again)
    if a.thin is not None:
        return thin_person(a.thin)
    if a.paint is not None:
        return paint_person(*a.paint)
    t0 = time.time()
    clock = lambda what: print(f"[people] {what}: {time.time() - t0:.0f} s", flush=True)  # noqa: E731
    people = all_people(a.again, list(range(len(pb.LOOKS))) if a.only is None else a.only)
    clock("shaped and dressed")
    pack(people, "CONVEX" if a.preview or a.meshes else "CONCAVE")
    clock("packed")
    levels = levels_of_all(people)
    clock("thinned")
    meshes = {}
    for n in people:
        for lv in range(3):
            m = pk.join([m for m in levels[lv][n] if m is not None])
            assert len(m.t) <= pg.BUDGET[lv], (n, lv, len(m.t))
            meshes[f"{n}_lod{lv}"] = (n, m)
        print(f"[people] {n}: {[len(meshes[f'{n}_lod{lv}'][1].t) for lv in range(3)]} triangles")
    a.out_dir.mkdir(parents=True, exist_ok=True)
    pk.write_glb(a.out_dir / "people.glb", meshes, {n: j for n, (_, j) in people.items()}, {"height_m": {l.name: l.height_m for l in pb.LOOKS}})
    if a.meshes:
        return
    colour, detail, _ = pictures(people, HIGH_PX // (2 if a.preview else 1))
    clock("painted")
    save(a.out_dir / "people_high.png", colour)
    save(a.out_dir / "people_high_detail.png", detail)
    save(a.out_dir / "people_potato.png", potato_picture(colour, detail))
    clock("done")


if __name__ == "__main__":
    main()
