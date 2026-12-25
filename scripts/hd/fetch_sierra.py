#!/usr/bin/env python3
"""Raw data for the free pack "HD Terrain: Sierra" (D-858).

  python3 scripts/hd/fetch_sierra.py heights|colour|outer_heights|outer_colour

Everything is work of the U.S. Geological Survey and in the public domain
(17 U.S.C. 105); the USGS asks to be named as the source:
  heights, core      3DEP 1 m lidar, projects CA_SierraNevada_B22 and
                     CA_FEMAR9Southeast_D24, read at 2 m, sampled at 2.5 m;
  heights, outside   3DEP 1/3 arc-second (10 m), sampled at 20 m;
  colour             The National Map, USGSImageryOnly (NAIP and other USGS
                     orthophotos), 1.25 m in the core, 10 m outside.
Results go to .cache/hd/sierra/. A step that was cut off goes on where it was.
"""

import io
import math
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
from cog import Cog, bilinear, get  # noqa: E402

OUT = Path(".cache/hd/sierra")
WEST, NORTH, SIDE = 376_000.0, 4_084_960.0, 40_960.0
O_WEST, O_NORTH, O_SIDE = 314_560.0, 4_146_400.0, 163_840.0
S3 = "https://prd-tnm.s3.amazonaws.com/StagedProducts/Elevation"
IMAGERY = "https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/export"
# Samples kept beyond the edge, for the borders of the tiles.
PAD = 8


def grid(name, n):
    path = OUT / f"{name}.npy"
    if path.exists():
        return np.lib.format.open_memmap(path, mode="r+")
    a = np.lib.format.open_memmap(path, mode="w+", dtype=np.float32, shape=(n, n))
    a[:] = np.nan
    return a


def heights():
    step, n = 2.5, 16384 + 1 + 2 * PAD
    a = grid("height_core", n)
    x = WEST + (np.arange(n) - PAD) * step
    y = NORTH - (np.arange(n) - PAD) * step
    files = {}
    for i in range(37, 42):
        for j in range(405, 410):
            for project in ("CA_SierraNevada_B22", "CA_FEMAR9Southeast_D24"):
                try:
                    files.setdefault((i, j), []).append(
                        Cog(f"{S3}/1m/Projects/{project}/TIFF/USGS_1M_11_x{i}y{j}_{project}.tif"))
                except FileNotFoundError:
                    pass
    block = 512

    def fill(at):
        bj, bi = at
        rows, cols = slice(bj, min(bj + block, n)), slice(bi, min(bi + block, n))
        if not np.isnan(a[rows, cols]).any():
            return
        px, py = np.meshgrid(x[cols], y[rows])
        got = a[rows, cols].copy()
        for cogs in files.values():
            for c in cogs:
                w = c.window(1, px.min() - 6, py.min() - 6, px.max() + 6, py.max() + 6)
                if w is None or not np.isnan(got).any():
                    continue
                v = bilinear(w[0], (px - w[1]) / w[3], (w[2] - py) / w[3])
                got = np.where(np.isnan(got), v, got)
        a[rows, cols] = got

    todo = [(j, i) for j in range(0, n, block) for i in range(0, n, block)]
    run(fill, todo, 12)
    a.flush()
    print(f"core heights: {np.isnan(a[::7, ::7]).mean() * 100:.3f}% missing, {np.nanmin(a[::7, ::7]):.0f} to {np.nanmax(a[::7, ::7]):.0f} m")


def lon_lat(east, north, middle=-117.0):
    """Degrees on GRS80 from UTM metres (Krueger's series)."""
    f = 1 / 298.257222101
    n = f / (2 - f)
    big = 6378137.0 / (1 + n) * (1 + n**2 / 4 + n**4 / 64)
    be = [n / 2 - 2 * n**2 / 3 + 37 * n**3 / 96, n**2 / 48 + n**3 / 15, 17 * n**3 / 480]
    de = [2 * n - 2 * n**2 / 3 - 2 * n**3, 7 * n**2 / 3 - 8 * n**3 / 5, 56 * n**3 / 15]
    xi, eta = north / (0.9996 * big), (east - 500_000) / (0.9996 * big)
    x = xi - sum(b * np.sin(2 * (k + 1) * xi) * np.cosh(2 * (k + 1) * eta) for k, b in enumerate(be))
    e = eta - sum(b * np.cos(2 * (k + 1) * xi) * np.sinh(2 * (k + 1) * eta) for k, b in enumerate(be))
    chi = np.arcsin(np.sin(x) / np.cosh(e))
    lat = chi + sum(d * np.sin(2 * (k + 1) * chi) for k, d in enumerate(de))
    return middle + np.degrees(np.arctan2(np.sinh(e), np.cos(x))), np.degrees(lat)


def outer_heights():
    step, n = 20.0, 8192 + 1 + 2 * PAD
    a = grid("height_outer", n)
    cogs = []
    for lat in (36, 37, 38):
        for lon in (118, 119, 120):
            name = f"n{lat}w{lon}"
            cogs.append(Cog(f"{S3}/13/TIFF/current/{name}/USGS_13_{name}.tif"))
    x, y = O_WEST + (np.arange(n) - PAD) * step, O_NORTH - (np.arange(n) - PAD) * step
    block = 512

    def fill(at):
        rows, cols = slice(at[0], min(at[0] + block, n)), slice(at[1], min(at[1] + block, n))
        if not np.isnan(a[rows, cols]).any():
            return
        px, py = lon_lat(*np.meshgrid(x[cols], y[rows]))
        got = a[rows, cols].copy()
        for c in cogs:
            s = 4 * c.step_of(1)
            w = c.window(1, px.min() - s, py.min() - s, px.max() + s, py.max() + s)
            if w is not None:
                v = bilinear(w[0], (px - w[1]) / w[3], (w[2] - py) / w[3])
                got = np.where(np.isnan(got), v, got)
        a[rows, cols] = got

    run(fill, [(j, i) for j in range(0, n, block) for i in range(0, n, block)], 12)
    a.flush()
    print(f"outer heights: {np.isnan(a[::5, ::5]).mean() * 100:.3f}% missing")


def pictures(name, west, north, side, step, threads):
    folder = OUT / name
    folder.mkdir(parents=True, exist_ok=True)
    size = 2048
    count = math.ceil(side / (size * step))

    def fetch(at):
        j, i = at
        path = folder / f"{j:02}_{i:02}.jpg"
        if path.exists():
            return
        x, y = west + i * size * step, north - j * size * step
        q = {"bbox": f"{x},{y - size * step},{x + size * step},{y}", "bboxSR": 26911, "imageSR": 26911,
             "size": f"{size},{size}", "format": "jpg", "f": "image"}
        for _ in range(4):
            data = get(IMAGERY, params=q)
            try:
                Image.open(io.BytesIO(data)).load()
            except OSError:
                continue
            path.write_bytes(data)
            return
        raise OSError(f"{path}: no picture")

    run(fetch, [(j, i) for j in range(count) for i in range(count)], threads)


def run(work, todo, threads):
    done, bad = 0, 0
    with ThreadPoolExecutor(threads) as pool:
        for f in [pool.submit(work, t) for t in todo]:
            try:
                f.result()
            except OSError as e:
                bad += 1
                print(e, flush=True)
            done += 1
            if done % max(1, len(todo) // 20) == 0:
                print(f"{done}/{len(todo)}", flush=True)
    if bad:
        sys.exit(f"{bad} pieces failed; run it again")


STEPS = {
    "heights": heights,
    "outer_heights": outer_heights,
    "colour": lambda: pictures("colour_core", WEST, NORTH, SIDE, 1.25, 6),
    "outer_colour": lambda: pictures("colour_outer", O_WEST, O_NORTH, O_SIDE, 10.0, 4),
}

if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] not in STEPS:
        sys.exit(__doc__)
    OUT.mkdir(parents=True, exist_ok=True)
    STEPS[sys.argv[1]]()
