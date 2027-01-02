#!/usr/bin/env python3
"""Buildings and bridges of the core of the Himalayas.

  python3 scripts/fetch_kashmir_houses.py

Writes data/terrain/himalayas/houses.bin, little endian:
  "HOUS", u32 version, u32 cells along a side, f32 side of a cell in metres,
  u32 number of houses in each cell, row by row from the north-west,
  then 9 bytes a house: u16 x, u16 z in the cell (1/65536 of its side), u8 long
  side, u8 short side (0.3 m), u8 direction (1/256 of half a turn, from east
  towards south), u8 height (0.1 m), u8 look. In a cell the largest come first.

Where the buildings stand and how large they are is real; it comes from the
Microsoft Global ML Building Footprints (ODbL 1.0), bridges from OpenStreetMap
(c) OpenStreetMap contributors (ODbL 1.0). This file is a derived database and
under the ODbL 1.0 too. The same run marks the ground under the houses as built
up in landuse.png. Heights, roofs and walls are invented: the source has
none. Buildings beside the two airfields are left out. Raw files are kept in
.cache/. Needs numpy, Pillow and requests.
"""

import gzip
import json
import struct
from pathlib import Path

import numpy as np
import requests
from PIL import Image

import fetch_himalayas as fh
import fetch_nordland as fn
import fetch_ways as fw

Image.MAX_IMAGE_PIXELS = None
TILE = (
    "https://minedbuildings.z5.web.core.windows.net/global-buildings/2026-02-03/"
    "global-buildings.geojsonl/RegionName=India/quadkey=123103210/"
    "part-00195-4feead82-d499-422b-94cb-c036c212127a.c000.csv.gz"
)
OUT = Path("data/terrain/himalayas/houses.bin")
CELL_M = 1_280.0
SIDE = round(fh.CORE_M / CELL_M)
UNIT_M, TALL_M = 0.3, 0.1
# Looks: roof in the low three bits, wall in the next three, then a flat roof.
TIN, RUST, RED, GREEN, BLUE, BROWN, PALE, SLAB = range(8)
FLAT, PIER, DECK = 64, 254, 255
# Middle, direction, and what is kept free from left to right and along two
# airfields.
FIELDS = [
    (-10_038.3, 5_000.7, 136.05, (-1_000.0, 560.0), (-2_950.0, 2_100.0)),
    (8_780.0, 17_300.0, 117.0, (-1_100.0, 1_100.0), (-2_100.0, 2_100.0)),
]


def outlines(path):
    """Middle, sides and direction of every outline inside the core, as boxes."""
    with gzip.open(path, "rt") as f:
        rings = [np.array(json.loads(line)["geometry"]["coordinates"][0], float) for line in f]
    sizes = np.array([len(r) for r in rings])
    p = np.concatenate(rings)
    e, n = fn.to_utm(p[:, 0], p[:, 1])
    x, z = e - fh.CENTRE_E, fh.CENTRE_N - n
    at = np.concatenate([[0], np.cumsum(sizes)])
    mx, mz = np.add.reduceat(x, at[:-1]) / sizes, np.add.reduceat(z, at[:-1]) / sizes
    keep = np.maximum(np.abs(mx), np.abs(mz)) < fh.CORE_M / 2 - 30.0
    out = []
    for k in np.flatnonzero(keep):
        ax, az = x[at[k] : at[k + 1]], z[at[k] : at[k + 1]]
        dx, dz = np.diff(ax), np.diff(az)
        length = np.hypot(dx, dz)
        ok = length > 0.5
        if not ok.any():
            continue
        ux, uz = dx[ok] / length[ok], dz[ok] / length[ok]
        a, b = np.outer(ux, ax) + np.outer(uz, az), np.outer(-uz, ax) + np.outer(ux, az)
        w, h = np.ptp(a, axis=1), np.ptp(b, axis=1)
        i = int((w * h).argmin())
        ma, mb = (a[i].min() + a[i].max()) / 2, (b[i].min() + b[i].max()) / 2
        cx, cz = ux[i] * ma - uz[i] * mb, uz[i] * ma + ux[i] * mb
        sx, sz = ax - ax[0], az - az[0]
        area = abs(np.sum(sx[:-1] * sz[1:] - sx[1:] * sz[:-1])) / 2
        # An angled outline fills only a part of its box.
        fill = min(max(area / max(w[i] * h[i], 1.0), 0.4), 1.0) ** 0.5
        turn = np.arctan2(uz[i], ux[i])
        if h[i] > w[i]:
            out.append((cx, cz, h[i] * fill, w[i] * fill, turn + np.pi / 2))
        else:
            out.append((cx, cz, w[i] * fill, h[i] * fill, turn))
    return np.array(out)


def beside_airfields(x, z):
    gone = np.zeros(len(x), bool)
    for fx, fz, heading, wide, long in FIELDS:
        h = np.radians(heading)
        along = (x - fx) * np.sin(h) - (z - fz) * np.cos(h)
        across = (x - fx) * np.cos(h) + (z - fz) * np.sin(h)
        gone |= (along > long[0]) & (along < long[1]) & (across > wide[0]) & (across < wide[1])
    return gone


def sampled(a, x, z):
    n = len(a)
    at = lambda v: np.clip(((v / fh.CORE_M + 0.5) * n).astype(int), 0, n - 1)
    return a[at(z), at(x)]


def houses(folder, rng):
    b = outlines(fetch_tile())
    x, z, long, short, turn = b.T
    rgba = np.asarray(Image.open(folder / "albedo.png"))
    ways = np.asarray(Image.open(folder / "ways.png")).astype(float)
    way = sampled(ways, x, z)
    # The offset is that of the texel's middle; add the way to the house.
    texel = fh.CORE_M / len(ways)
    mid = lambda v: (np.floor(v / texel) + 0.5) * texel
    ox, oz = (way[:, 0] - 128) / 2, (way[:, 1] - 128) / 2
    far = np.maximum(np.hypot(ox, oz), 1e-3)
    off = np.abs((ox - (x - mid(x))) * ox + (oz - (z - mid(z))) * oz) / far
    on_road = (way[:, 2] > 100) & (off < way[:, 3] * 0.1 + 0.25 * short)
    wet = sampled(rgba[..., 3], x, z) < 20
    small = long * short < 14.0
    print(f"{len(b)} outlines, left out: {beside_airfields(x, z).sum()} by airfields, {on_road.sum()} on roads, "
          f"{wet.sum()} on water, {small.sum()} tiny")  # fmt: skip
    keep = ~(beside_airfields(x, z) | on_road | wet | small)
    x, z, long, short, turn = (v[keep] for v in (x, z, long, short, turn))
    n, area = len(x), long * short
    # How built up it is: houses within a cell of 160 m.
    g = lambda v: np.clip(((v / fh.CORE_M + 0.5) * 256).astype(int), 0, 255)
    crowd = np.zeros((256, 256))
    np.add.at(crowd, (g(z), g(x)), area / 160.0**2)
    dense = np.clip(crowd[g(z), g(x)] / 0.35, 0, 1)
    r = rng.random((4, n))
    floors = np.where(area < 40, 1, 1 + (r[0] < 0.75) + (r[1] < 0.15 + 0.40 * dense) + (r[2] < 0.10 * dense))
    height = floors * 2.9 + 0.4 + 0.5 * r[3]
    hall = area > 520
    height = np.where(hall, 5.0 + 6.0 * r[1], height)
    # Tin roofs, painted or not; where the photograph is red, more red ones.
    rgb = sampled(rgba[..., :3], x, z).astype(float) + 1
    red = np.clip((rgb[:, 0] / rgb[:, 2] - 1.15) * 2.0, 0, 1)
    share = np.array([0.42, 0.14, 0.13, 0.10, 0.04, 0.10, 0.07])
    p = np.tile(share, (n, 1))
    p[:, RED] += 0.25 * red
    p[:, RUST] += 0.15 * red
    p = np.cumsum(p / p.sum(1, keepdims=True), 1)
    roof = (rng.random(n)[:, None] > p).sum(1).clip(0, 6)
    wall = np.searchsorted([0.38, 0.55, 0.72, 0.84, 0.94], rng.random(n))
    flat = (rng.random(n) < np.where(hall, 0.45, 0.07 + 0.08 * dense)) & (area > 40)
    roof = np.where(flat, SLAB, roof)
    return np.column_stack([x, z, long, short, turn, height, roof | wall << 3 | flat * FLAT])


def bridges(folder):
    """Decks over water, in pieces that fit the file, with piers between."""
    alpha = np.asarray(Image.open(folder / "albedo.png").getchannel("A"))
    q = np.asarray(Image.open(folder / "height.png")).astype(float)
    ron = (folder / "terrain.ron").read_text()
    low, high = (float(fh.re.search(rf"{k}: ([\d.]+)", ron)[1]) for k in ("min_m", "max_m"))
    ground = lambda x, z: float(sampled(low + q / 65535 * (high - low), np.array([x]), np.array([z]))[0])
    out, count = [], 0
    for en, tags in fw.overpass(None):
        if tags.get("bridge") in (None, "no") or not ({"highway", "railway"} & tags.keys()):
            continue
        xy = np.column_stack([en[:, 0] - fh.CENTRE_E, fh.CENTRE_N - en[:, 1]])
        if np.abs(xy).max() > fh.CORE_M / 2 - 200:
            continue
        step = np.hypot(*np.diff(xy, axis=0).T)
        way = np.concatenate([[0], np.cumsum(step)])
        pts = np.linspace(0, way[-1], max(int(way[-1] / 4), 2))
        px, pz = np.interp(pts, way, xy[:, 0]), np.interp(pts, way, xy[:, 1])
        if way[-1] < 14 or not (sampled(alpha, px, pz) < 60).any():
            continue
        kind = fw.HIGHWAYS.get(tags.get("highway", "").removesuffix("_link"), (0, 2.6))
        wide = 2 * kind[1] + 1.6
        top = max(ground(*xy[0]), ground(*xy[-1]), max(ground(a, b) for a, b in zip(px, pz)) + 3.0) + 0.3
        parts = max(int(np.ceil(way[-1] / 32.0)), 1)
        cut = np.linspace(-3.0, way[-1] + 3.0, parts + 1)
        cx = np.interp(cut, way, xy[:, 0]) if parts > 1 else xy[[0, -1], 0]
        cz = np.interp(cut, way, xy[:, 1]) if parts > 1 else xy[[0, -1], 1]
        for k in range(parts):
            dx, dz = cx[k + 1] - cx[k], cz[k + 1] - cz[k]
            mx, mz = (cx[k] + cx[k + 1]) / 2, (cz[k] + cz[k + 1]) / 2
            turn = np.arctan2(dz, dx)
            out.append((mx, mz, np.hypot(dx, dz) + 0.6, wide, turn, max(top - ground(mx, mz), 0.3), DECK))
            if k and np.hypot(dx, dz) > 1:
                up = top - ground(cx[k], cz[k])
                if up > 1.5:
                    out.append((cx[k], cz[k], wide * 0.8, 1.6, turn + np.pi / 2, up - 1.0, PIER))
        count += 1
    print(f"{count} bridges in {len(out)} pieces")
    return np.array(out)


def fetch_tile():
    path = fh.CACHE / "ms_123103210.csv.gz"
    if not path.is_file():
        r = requests.get(TILE, headers=fw.AGENT, timeout=600)
        r.raise_for_status()
        path.write_bytes(r.content)
    return path


def built_ground(folder, rows):
    """Land use `Village` under the houses, so that no tree stands in one."""
    path = folder / "landuse.png"
    lu = np.array(Image.open(path))
    n = len(lu)
    texel = fh.CORE_M / n
    for a, b in ((0, 0), (-0.3, -0.3), (0.3, -0.3), (0.3, 0.3), (-0.3, 0.3)):
        c, s = np.cos(rows[:, 4]), np.sin(rows[:, 4])
        x = rows[:, 0] + a * rows[:, 2] * c - b * rows[:, 3] * s
        z = rows[:, 1] + a * rows[:, 2] * s + b * rows[:, 3] * c
        i, j = (((v + fh.CORE_M / 2) / texel).astype(int).clip(0, n - 1) for v in (x, z))
        here = lu[j, i] != fn.LU_WATER
        lu[j[here], i[here]] = fn.VILLAGE
    Image.fromarray(lu).save(path, compress_level=6)


def mark_ground(folder):
    """The same for the houses that `folder` already has."""
    path = folder / "houses.bin"
    if not path.is_file():
        return
    raw = path.read_bytes()
    count = np.frombuffer(raw, "<u4", SIDE * SIDE, 16)
    cell = np.repeat(np.arange(SIDE * SIDE), count)
    b = np.frombuffer(raw, np.uint8, offset=16 + 4 * SIDE * SIDE).reshape(-1, 9).astype(float)
    x = (b[:, 0] + 256 * b[:, 1]) / 65536 * CELL_M + cell % SIDE * CELL_M - fh.CORE_M / 2
    z = (b[:, 2] + 256 * b[:, 3]) / 65536 * CELL_M + cell // SIDE * CELL_M - fh.CORE_M / 2
    rows = np.column_stack([x, z, b[:, 4] * UNIT_M, b[:, 5] * UNIT_M, b[:, 6] / 256 * np.pi])
    built_ground(folder, rows[b[:, 8] < PIER])


def pack(rows):
    x, z = rows[:, 0] + fh.CORE_M / 2, rows[:, 1] + fh.CORE_M / 2
    i, j = (x / CELL_M).astype(int), (z / CELL_M).astype(int)
    cell = j * SIDE + i
    special = rows[:, 6] >= PIER
    order = np.lexsort((-rows[:, 2] * rows[:, 3], ~special, cell))
    unit = lambda v, by, most: np.clip(np.round(v / by), 1, most).astype(int)
    rec = np.zeros(len(rows), [("x", "<u2"), ("z", "<u2"), ("l", "u1"), ("s", "u1"), ("t", "u1"), ("h", "u1"), ("k", "u1")])
    rec["x"] = np.minimum((x / CELL_M - i) * 65536, 65535)
    rec["z"] = np.minimum((z / CELL_M - j) * 65536, 65535)
    rec["l"], rec["s"] = unit(rows[:, 2], UNIT_M, 255), unit(rows[:, 3], UNIT_M, 255)
    rec["t"] = np.round(rows[:, 4] % np.pi / np.pi * 256).astype(int) % 256
    rec["h"], rec["k"] = unit(rows[:, 5], TALL_M, 255), rows[:, 6]
    head = b"HOUS" + struct.pack("<IIf", 1, SIDE, CELL_M)
    return head + np.bincount(cell, minlength=SIDE * SIDE).astype("<u4").tobytes() + rec[order].tobytes()


def main():
    homes = houses(OUT.parent, np.random.default_rng(5))
    built_ground(OUT.parent, homes)
    rows = np.concatenate([homes, bridges(OUT.parent)])
    raw = pack(rows)
    OUT.write_bytes(raw)
    print(f"{OUT}: {len(rows)} entries, {len(raw) / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
