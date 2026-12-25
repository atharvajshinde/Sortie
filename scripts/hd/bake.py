#!/usr/bin/env python3
"""Bakes a pack with finer data for a map (D-857, D-858).

  python3 scripts/hd/bake.py sierra --out /some/folder [--sample]

Reads what fetch_sierra.py or fetch_nordland.py left in .cache/hd/<map>/ and
writes hd-terrain-<map>.sortiepack; crates/sortie-terrain/src/pack.rs
describes the file. `--sample` writes the few tiles the tests use instead.
Needs numpy and Pillow, and about 4 GB of disk while it works.
"""

import argparse
import io
import math
import re
import shutil
import struct
import subprocess
import sys
import zlib
import multiprocessing
from pathlib import Path

import numpy as np
from PIL import Image

Image.MAX_IMAGE_PIXELS = None
ROOT = Path(__file__).resolve().parents[2]
TILE_M, SIDE_M = 640.0, 163_840.0
CORE_AT = 61_440.0
COLOUR, BORDER = 512, 4
HEIGHT, HBORDER = 261, 2
PAD = 8
# Width of the shore that scripts/fetch_nordland.py invents.
EDGE_M = 12_000.0
STEP = [0.04, 0.06, 0.10, 0.15, 0.25]

PACKS = {
    "sierra": {
        "title": "HD Terrain: Sierra",
        "edition": 1,
        "colour": True,
        "about": "Real heights every 2.5 to 5 m and colour every 1.25 to 2.5 m for the Owens Valley and the "
                 "Sierra crest, 20 m and 10 m for the country around, and the real buildings of the valley.",
        "credits": [
            "Heights: U.S. Geological Survey, 3D Elevation Program (projects CA_SierraNevada_B22, "
            "CA_FEMAR9Southeast_D24 and the 1/3 arc-second model). Public domain.",
            "Colour: U.S. Geological Survey, The National Map: Orthoimagery (USGSImageryOnly). Public domain.",
            "Buildings: USA Structures, FEMA, Oak Ridge National Laboratory and U.S. Geological Survey, "
            "CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Simplified to boxes.",
        ],
        "tiles": 2000,
    },
    "nordland": {
        "title": "HD Terrain: Nordland",
        "edition": 1,
        "colour": False,
        "about": "Real heights every 2.5 to 5 m for the coast around Bodø, 20 m for the country around, "
                 "and the real buildings.",
        "credits": [
            "Heights: NHM terrain model, ©Kartverket, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Resampled.",
            "Buildings: N50 Kartdata, ©Kartverket, CC BY 4.0. Simplified to boxes.",
        ],
        "tiles": 4096,
    },
}
G = {}


def linear(b):
    t = np.arange(256, dtype=np.float32) / 255
    return np.where(t <= 0.04045, t / 12.92, ((t + 0.055) / 1.055) ** 2.4).astype(np.float32)[b]


def srgb(c):
    c = np.clip(c, 0, 1)
    return (np.where(c <= 0.0031308, c * 12.92, 1.055 * np.power(c, 1 / 2.4) - 0.055) * 255 + 0.5).astype(np.uint8)


def resized(a, w, h=None):
    h = h or w
    if a.ndim == 3:
        return np.dstack([resized(a[..., k], w, h) for k in range(a.shape[2])])
    return np.asarray(Image.fromarray(a.astype(np.float32)).resize((w, h), Image.BILINEAR))


def blurred(a, r):
    for axis in (0, 1):
        pad = [(r + 1, r) if k == axis else (0, 0) for k in range(a.ndim)]
        c = np.cumsum(np.pad(a, pad, mode="edge"), axis=axis, dtype=np.float64)
        n = a.shape[axis]
        a = ((np.take(c, range(2 * r + 1, 2 * r + 1 + n), axis) - np.take(c, range(n), axis)) / (2 * r + 1)).astype(np.float32)
    return a


def smoothstep(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


# Colour ---------------------------------------------------------------------


def graded(folder, name, count, base, out):
    """The photographs with the large-scale colour of the game's own map,
    from which sun, shadows and haze are taken out already (D-854)."""
    size = 2048
    if out.exists():
        return np.load(out, mmap_mode="r")
    part = out.with_suffix(".part.npy")
    a = np.lib.format.open_memmap(part, mode="w+", dtype=np.uint8, shape=(count * size, count * size, 3))
    for j in range(count):
        for i in range(count):
            a[j * size : (j + 1) * size, i * size : (i + 1) * size] = np.asarray(
                Image.open(folder / name / f"{j:02}_{i:02}.jpg").convert("RGB"))
    # Everything at 10 m (40 m outside) to compare the two.
    game = np.asarray(Image.open(base).convert("RGB"))
    n = game.shape[0]
    small = np.zeros((n, n, 3), np.float32)
    f = count * size // n
    for j in range(0, n, 256):
        block = linear(np.asarray(a[j * f : (j + 256) * f]))
        small[j : j + 256] = block.reshape(-1, f, n, f, 3).mean((1, 3))
    want = blurred(linear(game), 1)
    have = blurred(small, 1)
    gain = np.clip(want / np.maximum(have, 2e-3), 0.35, 5.0)
    for j in range(0, n, 256):
        # One row more on both sides, so that strips meet.
        lo, hi = max(j - 1, 0), min(j + 257, n)
        g = np.dstack([
            np.asarray(Image.fromarray(gain[lo:hi, :, c]).resize((n * f, (hi - lo) * f), Image.BILINEAR))[(j - lo) * f : (j - lo + 256) * f]
            for c in range(3)
        ])
        s = np.s_[j * f : (j + 256) * f]
        a[s] = srgb(linear(np.asarray(a[s])) * g)
    a.flush()
    del a
    part.rename(out)
    return np.load(out, mmap_mode="r")


def halved(a):
    """Half the size, mean of four in linear light."""
    h, w = a.shape[0] // 2, a.shape[1] // 2
    out = np.zeros((h, w, 3), np.uint8)
    for j in range(0, h, 1024):
        b = linear(np.asarray(a[2 * j : 2 * (j + 1024)]))
        out[j : j + 1024] = srgb((b[0::2, 0::2] + b[1::2, 0::2] + b[0::2, 1::2] + b[1::2, 1::2]) / 4)
    return out


def bc1(px):
    """BC1 blocks of a picture (any size, padded to whole blocks)."""
    h, w = px.shape[:2]
    H, W = -(-h // 4) * 4, -(-w // 4) * 4
    px = np.pad(px, ((0, H - h), (0, W - w), (0, 0)), mode="edge")
    b = px.reshape(H // 4, 4, W // 4, 4, 3).transpose(0, 2, 1, 3, 4).reshape(-1, 16, 3).astype(np.float32)
    mid = b.mean(1, keepdims=True)
    d = b - mid
    cov = np.einsum("nki,nkj->nij", d, d)
    axis = np.tile(np.float32([0.5, 0.7, 0.5]), (len(b), 1)) + cov[:, 1] * 1e-6
    for _ in range(4):
        axis = np.einsum("nij,nj->ni", cov, axis)
        axis /= np.linalg.norm(axis, axis=1, keepdims=True) + 1e-9
    flat = np.abs(axis).sum(1) < 1e-3
    axis[flat] = 0.577
    t = np.einsum("nki,ni->nk", d, axis)
    lo, hi = t.min(1), t.max(1)
    inset = (hi - lo) / 20
    e0 = mid[:, 0] + axis * (hi - inset)[:, None]
    e1 = mid[:, 0] + axis * (lo + inset)[:, None]
    levels = np.float32([31, 63, 31])
    q0 = np.clip(np.round(e0 / 255 * levels), 0, levels).astype(np.int64)
    q1 = np.clip(np.round(e1 / 255 * levels), 0, levels).astype(np.int64)
    pack = lambda q: q[:, 0] << 11 | q[:, 1] << 5 | q[:, 2]
    c0, c1 = pack(q0), pack(q1)
    swap = c0 < c1
    c0, c1 = np.where(swap, c1, c0), np.where(swap, c0, c1)
    q0, q1 = np.where(swap[:, None], q1, q0), np.where(swap[:, None], q0, q1)
    p0, p1 = q0 * 255.0 / levels, q1 * 255.0 / levels
    pal = np.stack([p0, p1, (2 * p0 + p1) / 3, (p0 + 2 * p1) / 3], 1).astype(np.float32)
    dist = ((b[:, :, None] - pal[:, None]) ** 2).sum(-1)
    idx = dist.argmin(-1).astype(np.uint32)
    idx[c0 == c1] = 0
    bits = (idx << (2 * np.arange(16, dtype=np.uint32))).sum(1).astype(np.uint32)
    out = np.zeros(len(b), dtype=[("a", "<u2"), ("b", "<u2"), ("i", "<u4")])
    out["a"], out["b"], out["i"] = c0, c1, bits
    return out.tobytes()


def grey_png(a):
    f = io.BytesIO()
    Image.fromarray(a).save(f, "PNG", compress_level=9)
    return f.getvalue()


def colour_blob(px):
    planes = []
    side = COLOUR
    while True:
        blocks = np.frombuffer(bc1(px), np.uint8).reshape(-1, 8)
        planes.append(blocks.T.reshape(-1))
        if side == 1:
            break
        side //= 2
        p = linear(px)
        px = srgb((p[0::2, 0::2] + p[1::2, 0::2] + p[0::2, 1::2] + p[1::2, 1::2]) / 4)
    data = np.concatenate(planes)
    data = np.pad(data, (0, -len(data) % 128)).reshape(-1, 128)
    return grey_png(data)


def cut_colour(level, ix, iz):
    """A tile with its border. Interior texels are a little wider than those
    of the source, 504 to 512."""
    at = ix * TILE_M * 2**level, iz * TILE_M * 2**level
    in_core = level <= 2
    src = G["colour"][level]
    texel = 1.25 * 2**level
    off = CORE_AT if in_core else 0.0
    inner = COLOUR - 2 * BORDER
    p = lambda a: ((np.arange(COLOUR) + 0.5 - BORDER) / inner * TILE_M * 2**level + a - off) / texel - 0.5
    x, y = p(at[0]), p(at[1])
    n = src.shape[0]
    j0, i0 = max(int(y[0]) - 1, 0), max(int(x[0]) - 1, 0)
    s = linear(np.asarray(src[j0 : min(int(y[-1]) + 3, n), i0 : min(int(x[-1]) + 3, n)]))
    x, y = np.clip(x - i0, 0, s.shape[1] - 1.001), np.clip(y - j0, 0, s.shape[0] - 1.001)
    i, j = x.astype(int), y.astype(int)
    u, v = (x - i)[None, :, None].astype(np.float32), (y - j)[:, None, None].astype(np.float32)
    top = s[j][:, i] * (1 - u) + s[j][:, i + 1] * u
    low = s[j + 1][:, i] * (1 - u) + s[j + 1][:, i + 1] * u
    return srgb(top * (1 - v) + low * v)


# Heights --------------------------------------------------------------------


def game_heights(folder, prefix):
    text = (folder / "terrain.ron").read_text()
    m = re.search(f'"{prefix}height.png"' + r",\s*spacing_m: ([\d.]+),\s*min_m: ([-\d.]+),\s*max_m: ([-\d.]+)", text)
    _, lo, hi = map(float, m.groups())
    return lo + np.asarray(Image.open(folder / f"{prefix}height.png")).astype(np.float32) / 65535 * (hi - lo)


def off_base(folder, x, z):
    """0 on the airfields, 1 away from them, as relief.rs has it."""
    free = np.ones(np.broadcast(x, z).shape, np.float32)
    text = (folder / "terrain.ron").read_text()
    for m in re.finditer(r"center_x_m: ([-\d.]+),\s*center_z_m: ([-\d.]+).*?heading_deg: ([\d.]+),\s*length_m: ([\d.]+)", text, re.S):
        cx, cz, h, length = map(float, m.groups())
        s, c = math.sin(math.radians(h)), math.cos(math.radians(h))
        along = np.abs((x - cx) * s - (z - cz) * c) - (length / 2 + 420)
        across = (x - cx) * c + (z - cz) * s
        free = np.minimum(free, smoothstep(0, 260, np.maximum(along, np.maximum(-140 - across, across - 640))))
    return free


def settled(raw, game, step, folder, out, sea):
    """Real heights with holes filled from the game's, and level where its
    airfields are."""
    if out.exists():
        return np.load(out, mmap_mode="r")
    a = np.load(raw)
    n = a.shape[0]
    half = (n - 1 - 2 * PAD) * step / 2
    f = (game.shape[0] - 1) / (n - 1 - 2 * PAD)
    g = np.clip((np.arange(n) - PAD) * f, 0, game.shape[0] - 1.001)
    i = g.astype(int)
    u = (g - i).astype(np.float32)
    x = (np.arange(n) - PAD) * step - half
    for j in range(0, n, 256):
        s = slice(j, min(j + 256, n))
        rows, v = i[s], u[s][:, None]
        top = game[rows][:, i] * (1 - u) + game[rows][:, i + 1] * u
        low = game[rows + 1][:, i] * (1 - u) + game[rows + 1][:, i + 1] * u
        base = top * (1 - v) + low * v
        free = off_base(folder, x[None, :], x[s][:, None])
        real = np.where(np.isnan(a[s]), base, a[s])
        if sea:
            # The coast of the game stays, and so does the invented shore at
            # the edge of the map.
            real = np.where(base < 0.3, base, np.maximum(real, 0.6))
            to_edge = SIDE_M / 2 - np.maximum(np.abs(x[None, :]), np.abs(x[s][:, None]))
            free = free * smoothstep(EDGE_M, EDGE_M + 1000, to_edge)
        a[s] = base + (real - base) * free
    np.save(out.with_suffix(".part.npy"), a)
    out.with_suffix(".part.npy").rename(out)
    return np.load(out, mmap_mode="r")


def cut_height(level, ix, iz):
    grid, step, off = G["height"][0] if level <= 2 else G["height"][1]
    every = round(2.5 * 2**level / step)
    i0 = round((ix * TILE_M * 2**level - off) / step) + PAD
    j0 = round((iz * TILE_M * 2**level - off) / step) + PAD
    k = (np.arange(HEIGHT) - HBORDER) * every
    n = grid.shape[0]
    ii, jj = np.clip(i0 + k, 0, n - 1), np.clip(j0 + k, 0, n - 1)
    a = np.asarray(grid[jj[0] : jj[-1] + 1, ii[0] : ii[-1] + 1])
    a = a[np.ix_(jj - jj[0], ii - ii[0])]
    return a


def height_blob(a, level):
    lo, hi = float(a.min()), float(a.max())
    step = max(STEP[level], (hi - lo) / 65000)
    q = np.round((a - lo) / step).astype(np.uint16)
    return struct.pack("<ff", lo, step) + grey_png(q)


# Houses ---------------------------------------------------------------------


def cleared(rows, folder, core, sea):
    """The houses that stand clear of water, roads, streams and airfields. One
    that touches a road is moved aside by up to 12 m: the road drawn in the
    game is some metres off the real one."""
    ways = np.asarray(Image.open(folder / "ways.png")).astype(np.float32)
    lake = (np.asarray(Image.open(folder / "landuse.png")) & 15) == 15
    # The map takes dark crowns in a town for specks of water: less than 30 m
    # across does not count.
    wet = blurred(blurred(lake.astype(np.float32), 1) > 0.99, 1) > 0.01
    k = (np.arange(7) / 3 - 1).astype(np.float32)
    a, b = (t.ravel() for t in np.meshgrid(k, k))

    def points(h):
        c, s = np.cos(h[:, 4:5]), np.sin(h[:, 4:5])
        u, v = a * h[:, 2:3] / 2, b * h[:, 3:4] / 2
        return h[:, 0:1] + u * c - v * s, h[:, 1:2] + u * s + v * c

    def texel(raster, x, z):
        n = raster.shape[0]
        g = [np.clip(((p - CORE_AT) / 40_960.0 * n), 0, n - 1.001) for p in (x, z)]
        i, j = (t.astype(int) for t in g)
        return raster[j, i], [(t - np.floor(t) - 0.5) * 40_960.0 / n for t in g]

    def too_near(h):
        """How far each house must move, east and south."""
        t, here = texel(ways, *points(h))
        off = (t[..., :2] - 128) * 0.5
        rest = off - np.stack(here, -1)
        long = np.hypot(off[..., 0], off[..., 1])
        unit = np.where(long[..., None] > 0.75, off / np.maximum(long, 1e-3)[..., None], 0)
        d = np.where(long > 0.75, np.abs((rest * unit).sum(-1)), 0)
        need = np.where(t[..., 2] >= 30, np.maximum(t[..., 3] * 0.1 + 2.0 - d, 0), 0)
        worst = need.argmax(1)
        n = np.arange(len(h))
        # Away from the line as the middle of the house sees it.
        away = -unit[n, worst]
        side = np.sign((away * (-rest[n, len(a) // 2])).sum(1))
        return need[n, worst], away * np.where(side == 0, 1, side)[:, None]

    rows = rows.copy()
    start = rows[:, :2].copy()
    for _ in range(6):
        need, way = too_near(rows)
        rows[:, :2] += way * (need + 0.3 * (need > 0))[:, None]
    need, _ = too_near(rows)
    x, z = points(rows)
    road = (need > 0.5) | (np.hypot(*(rows[:, :2] - start).T) > 12)
    water = texel(wet, x, z)[0].any(1)
    if sea:
        # Ground this low is under the waves of the game.
        g = [((p - CORE_AT) / 20.0).astype(int) for p in (z, x)]
        low = np.minimum(core[g[0], g[1]], core[g[0] + 1, g[1] + 1])
        water |= (np.minimum(low, np.minimum(core[g[0] + 1, g[1]], core[g[0], g[1] + 1])) < 0.5).any(1)
    field = (off_base(folder, x - SIDE_M / 2, z - SIDE_M / 2) < 1).any(1)
    keep = ~(road | water | field)
    moved = (rows[:, :2] != start).any(1) & keep
    print(f"houses: {len(rows)}, kept {keep.sum()} ({moved.sum()} moved aside); on roads or streams {road.sum()}, "
          f"in water {water.sum()}, on an airfield {field.sum()}", flush=True)
    return rows[keep]


# Tiles ----------------------------------------------------------------------


def choose(name, folder, count):
    """The tiles of level 0: around the airfields and where missions, roads,
    rivers and houses are, then the most rugged ground."""
    n = 64
    mid = (np.arange(n) + 0.5) * TILE_M - n * TILE_M / 2
    x, z = np.meshgrid(mid, mid)
    text = (folder / "terrain.ron").read_text()
    score = np.zeros((n, n))
    for m in re.finditer(r"center_x_m: ([-\d.]+),\s*center_z_m: ([-\d.]+)", text):
        score += 4 * np.clip(2 - np.hypot(x - float(m[1]), z - float(m[2])) / 6000, 0, 1)
    m = re.search(r"x_m: ([-\d.]+),\s*altitude_m: [-\d.]+,\s*z_m: ([-\d.]+)", text)
    if m:
        score += 3 * np.clip(2 - np.hypot(x - float(m[1]), z - float(m[2])) / 4000, 0, 1)
    ways = np.asarray(Image.open(folder / "ways.png"))[..., 2]
    score += 2.0 * np.minimum((ways > 100).reshape(n, 32, n, 32).mean((1, 3)) * 8, 1)
    score += 1.2 * np.minimum((ways > 0).reshape(n, 32, n, 32).mean((1, 3)) * 5, 1)
    grid, _, _ = G["height"][0]
    h = np.asarray(grid[PAD : PAD + 16384 : 8, PAD : PAD + 16384 : 8])
    rough = np.hypot(*np.gradient(h, 20.0)).reshape(n, 32, n, 32).mean((1, 3))
    score += 1.6 * np.minimum(rough / 0.8, 1)
    if name in G["wet"]:
        score[G["wet"][name]] = -1
    order = np.argsort(-score.ravel())[:count]
    return {(int(k % n) + 96, int(k // n) + 96) for k in order if score.ravel()[k] >= 0}


def make(job):
    kind, level, ix, iz = job
    if kind == 0:
        return job, colour_blob(cut_colour(level, ix, iz))
    if kind == 1:
        a = cut_height(level, ix, iz)
        # The sea is flat enough.
        if G["sea"] and a.max() < 0.6:
            return job, None
        return job, height_blob(a, level)
    rows = G["houses"][(ix, iz)]
    return job, rows.astype("<f4").tobytes()


def write(path, info, blobs, tiles):
    """`blobs` are keys with the length and checksum of each tile, in the order
    in which the file `tiles` has them."""
    text = info.encode()
    head = 32 + len(text) + 32 * len(blobs)
    index, at = b"", head
    for (kind, level, ix, iz), length, crc in blobs:
        index += struct.pack("<BBHIIQIII", kind, level, 0, ix, iz, at, length, crc, 0)
        at += length
    body = text + index
    part = path.with_suffix(".part")
    with part.open("wb") as f:
        f.write(b"SORTIEHD" + struct.pack("<IIIQI", 1, len(text), len(blobs), at, zlib.crc32(body)) + body)
        with tiles.open("rb") as t:
            shutil.copyfileobj(t, f, 1 << 24)
    part.rename(path)


def ron(name, p):
    q = lambda s: '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'
    return (f"(title: {q(p['title'])}, map: {q(name)}, edition: {p['edition']}, about: {q(p['about'])}, "
            f"credits: [{', '.join(map(q, p['credits']))}], colour: {str(p['colour']).lower()})")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("map", choices=PACKS)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--sample", action="store_true")
    ap.add_argument("--jobs", type=int, default=6)
    o = ap.parse_args()
    p, raw = PACKS[o.map], ROOT / ".cache/hd" / o.map
    folder = ROOT / "data/terrain" / o.map
    core, outer = game_heights(folder, ""), game_heights(folder, "outer_")
    G["sea"] = sea = "sea_level_m: Some" in (folder / "terrain.ron").read_text()
    G["height"] = [
        (settled(raw / "height_core.npy", core, 2.5, folder, raw / "settled_core.npy", sea), 2.5, CORE_AT),
        (settled(raw / "height_outer.npy", outer, 20.0, folder, raw / "settled_outer.npy", sea), 20.0, 0.0),
    ]
    G["wet"] = {}
    if G["sea"]:
        h = np.asarray(G["height"][0][0][PAD : PAD + 16384 : 8, PAD : PAD + 16384 : 8])
        G["wet"][o.map] = h.reshape(64, 32, 64, 32).max((1, 3)) < 0.6
    if p["colour"]:
        c0 = graded(raw, "colour_core", 16, folder / "albedo.png", raw / "graded_core.npy")
        o0 = graded(raw, "colour_outer", 8, folder / "outer_albedo.png", raw / "graded_outer.npy")
        c1 = halved(c0)
        c2 = halved(c1)
        c3 = halved(c2)
        o0 = np.array(o0)
        o0[6144:10240, 6144:10240] = c3
        G["colour"] = {0: c0, 1: c1, 2: c2, 3: o0, 4: halved(o0)}
    G["houses"] = {}
    if (raw / "houses.npy").exists():
        rows = cleared(np.load(raw / "houses.npy"), folder, core, sea)
        key = (rows[:, :2] // (TILE_M * 4)).astype(int)
        for k in np.unique(key, axis=0):
            G["houses"][tuple(map(int, k))] = rows[(key == k).all(1)]
    kinds = [0, 1] if p["colour"] else [1]
    fine = choose(o.map, folder, p["tiles"])
    jobs = [(k, 0, x, z) for k in kinds for x, z in sorted(fine)]
    for level, lo, n in ((1, 48, 32), (2, 24, 16), (3, 0, 32), (4, 0, 16)):
        jobs += [(k, level, lo + x, lo + z) for k in kinds for z in range(n) for x in range(n)]
    jobs += [(2, 2, x, z) for x, z in sorted(G["houses"])]
    if o.sample:
        # The threshold of runway 34 and its parents.
        near = [j for j in jobs if j[0] == 2]
        near.sort(key=lambda j: abs(j[2] - 36) + abs(j[3] - 35))
        jobs = [(0, 2, 36, 35), (1, 2, 36, 35), (1, 1, 72, 71)] + near[:1]
    blobs, sizes = [], {}
    o.out.mkdir(parents=True, exist_ok=True)
    path = o.out / ("sample.sortiepack" if o.sample else f"hd-terrain-{o.map}.sortiepack")
    tiles = path.with_suffix(".tiles")
    # Straight to the disk: a whole pack does not fit into memory beside the maps.
    with multiprocessing.get_context("fork").Pool(o.jobs) as pool, tiles.open("wb") as f:
        for k, (job, data) in enumerate(pool.imap(make, jobs, 8)):
            if data is not None:
                f.write(data)
                blobs.append((job, len(data), zlib.crc32(data)))
                n, b = sizes.get(job[:2], (0, 0))
                sizes[job[:2]] = (n + 1, b + len(data))
            if k % 1000 == 0:
                print(f"{k}/{len(jobs)}", flush=True)
    write(path, ron(o.map, p), blobs, tiles)
    tiles.unlink()
    for (kind, level), (n, b) in sorted(sizes.items()):
        print(f"{['colour', 'heights', 'houses'][kind]} level {level}: {n} tiles, {b / 1e6:.1f} MB")
    print(f"{path}: {path.stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
