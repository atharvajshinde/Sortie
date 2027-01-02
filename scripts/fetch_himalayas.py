#!/usr/bin/env python3
"""Offline fetcher and baker of "Himalayas": the Kashmir valley with Srinagar
airport, and the high range east of it up to Nun and Kun.

Needs only numpy, Pillow and requests. Raw downloads are cached under
`.cache/terrain/himalayas/` (about 500 MB), so a second run is offline. Sources:
  - Heights: Copernicus DEM GLO-30 (free licence, see assets/CREDITS.md)
  - Colour: nine Sentinel-2 scenes of 19 September 2022, see himalayas_scene.py
    (contains modified Copernicus Sentinel data 2022)
  - Colour under the few clouds of that day and of the far land: EOX Sentinel-2
    cloudless 2016, WMS layer `s2cloudless` (CC BY 4.0). Later years of that
    mosaic are non-commercial and must not be used.
  - Land cover and water: ESA WorldCover 2021 v200 (CC BY 4.0)
  - Runway and civil side of the airport: OpenStreetMap (ODbL 1.0); beacon: OurAirports (public domain)
  - Close-up detail: `detail.png` of the Sierra map (Poly Haven, CC0)

The file set, the sizes and the rules at the border are those of
`scripts/fetch_terrain.py` and `scripts/fetch_nordland.py`, whose functions are
used where they fit. What differs: the detailed core is not in the middle of
the outer map. Nun is 115 km from the airport, and only with the airport far in
the west do both fit, so the outer map lies 40.96 km farther east.

    python3 scripts/fetch_himalayas.py --preview .scratch/him/preview
"""

from __future__ import annotations

import argparse
import functools
import io
import math
import pathlib
import re
import time
import zlib

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

import fetch_nordland as fn
import fetch_terrain as ft
import himalayas_scene as scene

DEM = (
    "https://copernicus-dem-30m.s3.amazonaws.com/Copernicus_DSM_COG_10_{tile}_DEM/"
    "Copernicus_DSM_COG_10_{tile}_DEM.tif"
)
DEM_LATS, DEM_LONS = (33, 34), (74, 75, 76)
COVER_TILES = ("N33E072", "N33E075")
CACHE = pathlib.Path(".cache/terrain/himalayas")

# UTM zone 43N; the functions of Nordland work in any zone.
fn._LON0 = math.radians(75.0)
fn.CACHE = CACHE

CORE_M, OUTER_M = ft.CORE_EXTENT_M, ft.OUTER_EXTENT_M
HN, AN = ft.HEIGHT_SIZE, ft.ALBEDO_SIZE
# How far the middle of the outer map lies east of the core's. A multiple of
# 20,480 m keeps the core on whole nodes of the terrain's tree.
SHIFT_M = 40_960.0
SHIFT_CELLS = round(SHIFT_M / 80.0)

# The real runway 13/31: middle and heading from its line in OpenStreetMap,
# which the photograph of 2022 confirms, and its published length. The ends that
# OurAirports gives lie up to 43 m beside it.
RUNWAY_XZ = (-10_038.3, 5_000.7)
# Landing towards the south-east (13) is "along the heading".
HEADING = 136.05
RUNWAY_LEN_M, RUNWAY_WID_M = 3_685.0, 45.0
# Published elevation of the airport: 5,429 ft.
RUNWAY_ELEV_M = 1_654.8

# The middle of the world in UTM zone 43.
CENTRE_E, CENTRE_N = 489_149, 3_765_754
fn.RUNWAY = (*RUNWAY_XZ, RUNWAY_ELEV_M, HEADING, RUNWAY_LEN_M, RUNWAY_WID_M)


def beside_airport(across, along):
    """Metres from the ground that is level: the field, the base to the right,
    the apron of the airliners to the left and the north-west end of the
    taxiway (`Layout::Srinagar` in `airfield.rs`)."""
    def outside(a0, a1, l0, l1):
        da = np.maximum(np.maximum(a0 - across, across - a1), 0.0)
        return np.hypot(da, np.maximum(np.maximum(l0 - along, along - l1), 0.0))

    near = outside(-90.0, 262.0, -0.5 * RUNWAY_LEN_M - 90.0, 0.5 * RUNWAY_LEN_M + 90.0)
    for more in ((186.0, 446.0, -579.0, 501.0), (-490.0, -60.0, -2_165.0, -1_530.0), (-90.0, 140.0, -2_100.0, -1_900.0)):
        near = np.minimum(near, outside(*more))
    return near



def beside_old_aprons(across, along):
    """Metres from the real aprons and shelters that this map leaves out."""
    near = np.full(np.shape(across), np.inf)
    for a0, a1, l0, l1 in ((-90.0, 470.0, -2_100.0, 1_950.0), (-330.0, 0.0, 820.0, 1_950.0), (-640.0, 0.0, -2_850.0, -2_150.0)):
        da = np.maximum(np.maximum(a0 - across, across - a1), 0.0)
        near = np.minimum(near, np.hypot(da, np.maximum(np.maximum(l0 - along, along - l1), 0.0)))
    return near


fn.beside_base = beside_airport

# Free flight: x, altitude, z, heading, speed. Over the valley, towards the
# range.
START = (-9_000.0, 3_200.0, 9_000.0, 40.0, 250.0)
# The plain beyond the map: the floor of the valley.
BASE_M = 1_575.0
EDGE_M = ft.OUTER_EDGE_BLEND_M  # only for maps without a picture
CLOUDS_OVER_M = 4_950.0


# ------------------------------------------------------------------- sources


def unpack_dem(raw: bytes, n: int = 3600) -> np.ndarray:
    """One tile of `n` x `n` samples. Its floats are stored as differences of bytes."""
    t = fn.struct
    (at,) = t.unpack_from("<I", raw, 4)
    (count,) = t.unpack_from("<H", raw, at)
    tags = {}
    for k in range(count):
        tag, kind, many = t.unpack_from("<HHI", raw, at + 2 + 12 * k)
        if kind in (3, 4):
            fmt = f"<{many}{'H' if kind == 3 else 'I'}"
            where = at + 10 + 12 * k
            if t.calcsize(fmt) > 4:
                (where,) = t.unpack_from("<I", raw, where)
            tags[tag] = t.unpack_from(fmt, raw, where)
    assert (tags[256][0], tags[257][0], tags[258][0], tags[259][0], tags[317][0]) == (n, n, 32, 8, 3)
    side = tags[322][0]
    across = -(-n // side)
    out = np.empty((across * side, across * side), dtype=np.float32)
    for k, (offset, size) in enumerate(zip(tags[324], tags[325])):
        rows = np.frombuffer(zlib.decompress(raw[offset : offset + size]), np.uint8).reshape(side, 4 * side)
        planes = np.cumsum(rows, axis=1, dtype=np.uint8).reshape(side, 4, side)
        y, x = k // across * side, k % across * side
        out[y : y + side, x : x + side] = np.ascontiguousarray(planes.transpose(0, 2, 1)).view(">f4")[..., 0]
    return out[:n, :n]


@functools.cache
def dem() -> np.ndarray:
    """Every tile in one picture. Samples lie on whole seconds of arc, the
    first at the north-west corner."""
    def one(lat: int, lon: int) -> np.ndarray:
        tile = f"N{lat}_00_E{lon:03}_00"
        # The name that a plain download has is used too.
        plain = CACHE / f"Copernicus_DSM_COG_10_{tile}_DEM.tif"
        raw = plain.read_bytes() if plain.is_file() else fn.fetch(
            DEM.format(tile=tile), {}, f"dem_{tile}.tif", lambda b: b[:4] == b"II*\0")  # fmt: skip
        return unpack_dem(raw)

    return np.block([[one(lat, lon) for lon in DEM_LONS] for lat in reversed(DEM_LATS)])


def centre(extent_m: float) -> tuple[float, float]:
    return CENTRE_E + (SHIFT_M if extent_m == OUTER_M else 0.0), CENTRE_N


def lonlat(extent_m: float, at_x: np.ndarray, at_z: np.ndarray):
    """Longitude and latitude at metres from the middle of a map, bilinear
    between exact points 1.28 km apart or less."""
    knots = 129
    ring = np.linspace(-extent_m / 2, extent_m / 2, knots)
    e, n = centre(extent_m)
    grids = fn.to_lonlat(*np.meshgrid(e + ring, n - ring))

    def split(a):
        p = (a / extent_m + 0.5) * (knots - 1)
        i = np.clip(p.astype(int), 0, knots - 2)
        return i, p - i

    (i, f), (j, g) = split(at_x), split(at_z)
    g = g[:, None]

    def blend(a):
        line = a[j] * (1 - g) + a[j + 1] * g
        return line[:, i] * (1 - f) + line[:, i + 1] * f

    return blend(grids[0]), blend(grids[1])


def heights(extent_m: float, size: int) -> np.ndarray:
    """Heights at `size` x `size` points from edge to edge, row 0 = north.
    Cubic, because the source is coarser than the core's points."""
    src = dem()
    at = np.linspace(-extent_m / 2, extent_m / 2, size)
    out = np.empty((size, size), dtype=np.float32)

    def weights(f):
        """Catmull and Rom's spline."""
        return (
            ((-0.5 * f + 1.0) * f - 0.5) * f,
            (1.5 * f - 2.5) * f * f + 1.0,
            ((-1.5 * f + 2.0) * f + 0.5) * f,
            (0.5 * f - 0.5) * f * f,
        )

    def band(y: int) -> None:
        lon, lat = lonlat(extent_m, at, at[y : y + 256])
        px, py = (lon - DEM_LONS[0]) * 3600.0, (DEM_LATS[-1] + 1 - lat) * 3600.0
        ix, iy = px.astype(np.int32), py.astype(np.int32)
        wx = weights((px - ix).astype(np.float32))
        wy = weights((py - iy).astype(np.float32))
        total = np.zeros(px.shape, dtype=np.float32)
        for j in range(4):
            row = sum(src[iy + j - 1, ix + i - 1] * wx[i] for i in range(4))
            total += row * wy[j]
        out[y : y + 256] = total

    fn.parallel([lambda y=y: band(y) for y in range(0, size, 256)])
    return out


def satellite(extent_m: float, tag: str) -> np.ndarray:
    """Sentinel-2 colour at AN x AN pixels, row 0 = north."""
    texel = extent_m / AN
    at = (np.arange(AN) + 0.5) * texel - extent_m / 2
    ring = np.linspace(-extent_m / 2, extent_m / 2, 65)
    lon, lat = lonlat(extent_m, ring, ring)
    dlat = texel / 110_900.0
    dlon = dlat / math.cos(math.radians(34.03))
    lon0, lat1 = lon.min() - 4 * dlon, lat.max() + 4 * dlat
    nx = math.ceil((lon.max() + 4 * dlon - lon0) / dlon / 1024)
    ny = math.ceil((lat1 - lat.min() + 4 * dlat) / dlat / 1024)
    mosaic = np.empty((ny * 1024, nx * 1024, 3), dtype=np.uint8)

    def job(tx: int, ty: int) -> None:
        box = (
            lon0 + tx * 1024 * dlon,
            lat1 - (ty + 1) * 1024 * dlat,
            lon0 + (tx + 1) * 1024 * dlon,
            lat1 - ty * 1024 * dlat,
        )
        params = {
            "service": "WMS", "version": "1.1.1", "request": "GetMap",
            "layers": "s2cloudless", "styles": "", "srs": "EPSG:4326",
            "bbox": ",".join(f"{v:.8f}" for v in box),
            "width": "1024", "height": "1024", "format": "image/jpeg",
        }  # fmt: skip
        raw = fn.fetch(fn.WMS, params, f"s2_{tag}_{tx}_{ty}.jpg", lambda b: b[:2] == b"\xff\xd8")
        mosaic[ty * 1024 : (ty + 1) * 1024, tx * 1024 : (tx + 1) * 1024] = np.array(
            Image.open(io.BytesIO(raw)).convert("RGB"))  # fmt: skip

    fn.parallel([lambda tx=tx, ty=ty: job(tx, ty) for ty in range(ny) for tx in range(nx)])
    out = np.empty((AN, AN, 3), dtype=np.uint8)
    for y in range(0, AN, 256):
        lon, lat = lonlat(extent_m, at, at[y : y + 256])
        px, py = (lon - lon0) / dlon - 0.5, (lat1 - lat) / dlat - 0.5
        ix, iy = px.astype(np.int32), py.astype(np.int32)
        fx, fy = (px - ix)[..., None].astype(np.float32), (py - iy)[..., None].astype(np.float32)
        top = mosaic[iy, ix] * (1 - fx) + mosaic[iy, ix + 1] * fx
        low = mosaic[iy + 1, ix] * (1 - fx) + mosaic[iy + 1, ix + 1] * fx
        out[y : y + 256] = np.round(top * (1 - fy) + low * fy)
    return out


def land_cover(extent_m: float, tag: str, fine: int) -> tuple[np.ndarray, np.ndarray]:
    """The commonest dry WorldCover class and the share of water (0..255) of
    every texel, from `fine` x `fine` points in it."""
    done = CACHE / f"cover_{tag}_{fine}.npy"
    if done.is_file():
        both = np.load(done)
        return both[0], both[1]
    tiffs = []
    for tile in COVER_TILES:
        plain = CACHE / f"worldcover_{tile}.tif"
        tiffs.append(fn.Tiff(plain.read_bytes() if plain.is_file() else fn.fetch(
            fn.WORLDCOVER.format(tile=tile), {}, f"worldcover_{tile}.tif", lambda b: b[:4] == b"II*\0")))  # fmt: skip
    codes = (fn.TREE, fn.SHRUB, fn.GRASS, fn.CROP, fn.BUILT, fn.BARE, fn.ICE, fn.WETLAND, fn.MOSS)
    lut = np.zeros(256, dtype=np.uint8)
    lut[list(codes)] = np.arange(1, len(codes) + 1)
    lut[fn.WATER] = 10
    at = (np.arange(AN * fine) + 0.5) / (AN * fine) * extent_m - extent_m / 2
    both = np.empty((2, AN, AN), dtype=np.uint8)

    def band(y: int) -> None:
        lon, lat = lonlat(extent_m, at, at[y * fine : (y + 64) * fine])
        px = np.floor((lon - 72.0) * 12_000.0).astype(np.int32)
        py = np.floor((36.0 - lat) * 12_000.0).astype(np.int32)
        key = (py // 1024) * 256 + (px % 36_000) // 1024 + (px // 36_000) * 65_536
        code = np.empty(px.shape, dtype=np.uint8)
        for k in np.unique(key):
            here = key == k
            t = tiffs[k >> 16].tile(((k & 0xFFFF) >> 8) * 36 + (k & 0xFF))
            code[here] = 6 if t is None else lut[t[py[here] % 1024, (px[here] % 36_000) % 1024]]
        code[code == 0] = 6  # not mapped: bare
        cells = code.reshape(64, fine, AN, fine).transpose(0, 2, 1, 3).reshape(64, AN, -1)
        both[1, y : y + 64] = np.round((cells == 10).mean(axis=2) * 255)
        counts = np.stack([(cells == c).sum(axis=2) for c in range(1, 10)])
        best = np.array(codes, dtype=np.uint8)[counts.argmax(axis=0)]
        both[0, y : y + 64] = np.where(counts.max(axis=0) > 0, best, fn.GRASS)

    fn.parallel([lambda y=y: band(y) for y in range(0, AN, 64)])
    np.save(done, both)
    return both[0], both[1]


def photograph(extent_m: float, level: int) -> np.ndarray:
    """Share of the light that the ground throws back, from the scenes of 2022."""
    e, n = centre(extent_m)
    done = CACHE / f"scene_{level}.npy"
    if not done.is_file():
        np.save(done, np.round(scene.colour(e - extent_m / 2, n + extent_m / 2, extent_m, level) * 1e4).astype(np.uint16))
    return scene.crisp(np.load(done).astype(np.float32) * 1e-4, 0.55 if level == 0 else 0.35)


def spread(mask: np.ndarray, r: int) -> np.ndarray:
    """A mask grown by about `r` pixels, with a soft rim of as much again."""
    small = Image.fromarray((mask * 255).astype(np.uint8)).resize((AN // 4, AN // 4), Image.BOX)
    grown = small.filter(ImageFilter.MaxFilter(2 * max(r // 4, 1) + 1)).filter(ImageFilter.BoxBlur(r / 4))
    return np.asarray(grown.resize((AN, AN), Image.BILINEAR)).astype(np.float32) / 255.0


def fitted(old: np.ndarray, fit: np.ndarray) -> np.ndarray:
    return np.clip(old * fit[:, 0] + fit[:, 1], 0.004, 1.0)


def without_clouds(new: np.ndarray, old: np.ndarray, cover: np.ndarray):
    """Takes the clouds of that day, their shadows and the corner that no scene
    reaches from the older mosaic, fitted to the tones of the new one."""
    old = fn.TO_LINEAR[old]
    light, was = new @ fn.LUMA, old @ fn.LUMA
    white = (light > 0.26) & (light > 2.2 * was + 0.03) & (cover != fn.ICE)
    # East of 75.6 degrees what is white and new is snow.
    white[:, AN * 58 // 100 :] = False
    whole = np.asarray(Image.fromarray((white * 255).astype(np.uint8)).filter(ImageFilter.MedianFilter(5))) > 0
    cloud = spread(whole, 10)
    # Shadows lie up to 1.6 km to the north-north-west, away from the sun.
    dark = np.zeros_like(whole)
    for k in range(4, 40, 4):
        dark |= np.roll(np.roll(whole, -k, 0), -k // 2, 1)
    shade = spread(dark & (light < 0.6 * np.median(light)), 8)
    bad = np.maximum(np.maximum(cloud, shade), spread(new.min(axis=2) <= 0, 12))[..., None]
    good = (bad[..., 0] == 0) & (light < 0.3)
    fit = np.array([np.polyfit(old[good][::97, k], new[good][::97, k], 1) for k in range(3)], np.float32)
    print(f"      clouds and their shadows: {(bad > 0.5).mean():.2%}")
    bad = np.clip(bad * 2.0, 0.0, 1.0)
    return new * (1 - bad) + fitted(old, fit) * bad, fit


def without_roofs(h: np.ndarray, cover: np.ndarray, spacing: float) -> np.ndarray:
    """The heights were measured on roofs and tree tops. Level land becomes as
    smooth as it is, a city more so; slopes stay."""
    def soft(a, reach_m):
        r = max(round(reach_m / spacing), 1)
        for axis in (0, 1):
            pad = [(r, r) if k == axis else (0, 0) for k in (0, 1)]
            c = np.cumsum(np.pad(a, pad, mode="edge").astype(np.float64), axis=axis)
            c = np.concatenate([np.zeros_like(np.take(c, [0], axis)), c], axis=axis)
            n = a.shape[axis]
            a = ((np.take(c, range(2 * r + 1, n + 2 * r + 1), axis) - np.take(c, range(n), axis)) / (2 * r + 1)).astype(np.float32)
        return a

    smooth = soft(soft(h, 70.0), 70.0)
    gz, gx = np.gradient(soft(smooth, 90.0), spacing)
    level = 1.0 - ft.smoothstep(0.025, 0.070, np.hypot(gx, gz))
    n = len(h)
    at = np.minimum(np.arange(n) * AN // (n - 1), AN - 1)
    built = np.clip(soft((cover == fn.BUILT)[np.ix_(at, at)].astype(np.float32), 120.0) * 1.6, 0.0, 1.0)
    return h + (smooth - h) * (level * (0.65 + 0.35 * built)).astype(np.float32)


def gather() -> dict[str, np.ndarray]:
    """Every source on the map's grids."""
    src = {
        "core_h": heights(CORE_M, HN),
        # Twice as fine as needed, so that the outer map can average.
        "outer_h": heights(OUTER_M, 2 * HN - 1),
    }
    dem.cache_clear()
    src["core_c"], src["core_w"] = land_cover(CORE_M, "core", 2)
    src["outer_c"], src["outer_w"] = land_cover(OUTER_M, "outer", 4)
    src["core_h"] = without_roofs(src["core_h"], src["core_c"], CORE_M / (HN - 1))
    src["outer_h"] = without_roofs(src["outer_h"], src["outer_c"], OUTER_M / (2 * HN - 2))
    src["core_rgb"] = photograph(CORE_M, 0)
    src["outer_rgb"], src["fit"] = without_clouds(photograph(OUTER_M, 2), satellite(OUTER_M, "outer"), src["outer_c"])
    return src


# ------------------------------------------------------------------- heights

# Published heights of summits (Survey of India, as quoted by Wikipedia). Data
# with a point every 30 m rounds the sharp ones off by up to 1 %.
SUMMITS = {
    "Nun": (76.0217, 33.9800, 7_135.0),
    "Kun": (76.0568, 34.0130, 7_077.0),
}


def grid(extent_m: float, n: int, centres: bool):
    """World x and z of `n` x `n` texel centres or height points."""
    x, z = fn.grid_xz(extent_m, n, centres)
    return x + (SHIFT_M if extent_m == OUTER_M else 0.0), z


def raise_summits(h: np.ndarray) -> None:
    """Gives the highest point beside each listed summit its published height,
    and half of the difference to the points round it."""
    for name, (lon, lat, published) in SUMMITS.items():
        e, n = fn.to_utm(lon, lat)
        i = round((float(e) - CENTRE_E - SHIFT_M + OUTER_M / 2) / 80.0)
        j = round((CENTRE_N - float(n) + OUTER_M / 2) / 80.0)
        r = 9
        near = h[j - r : j + r + 1, i - r : i + r + 1]
        b, a = np.unravel_index(near.argmax(), near.shape)
        j, i = j - r + int(b), i - r + int(a)
        lift = published - float(h[j, i])
        print(f"      {name}: {h[j, i]:.0f} m in the data, {published:.0f} m published, "
              f"at x {i * 80 - OUTER_M / 2 + SHIFT_M:.0f}, z {j * 80 - OUTER_M / 2:.0f}")  # fmt: skip
        assert 0.0 <= lift < 130.0, name
        h[j - 1 : j + 2, i - 1 : i + 2] += 0.5 * lift
        h[j, i] += 0.5 * lift


def rolled(outer: np.ndarray) -> np.ndarray:
    """The outer map moved so that the core is in its middle, where the
    functions of the Sierra look for it."""
    return np.roll(outer, round(SHIFT_M / OUTER_M * (outer.shape[1] // 2 * 2)), axis=1)


def join(core: np.ndarray, outer: np.ndarray):
    """Quantises both maps to one range and makes them agree at the border."""
    z0 = ft.CORE_OFFSET_CELLS
    x0 = z0 - SHIFT_CELLS
    here = np.s_[z0 : z0 + ft.CORE_CELLS_IN_OUTER + 1, x0 : x0 + ft.CORE_CELLS_IN_OUTER + 1]
    outer = outer.copy()
    outer[here] = core[::4, ::4]
    coarse = ft.eval_outer_triangulated_on_core(rolled(outer))
    i = np.arange(HN)
    cells = np.minimum(np.minimum(i, HN - 1 - i)[None, :], np.minimum(i, HN - 1 - i)[:, None])
    w = ft.smoothstep(0.0, ft.CORE_HEIGHT_BLEND_M / 20.0, cells.astype(np.float32))
    core = coarse * (1 - w) + core * w
    # No spare room: the menu shows these two as the lowest and highest ground.
    min_m = float(math.floor(min(core.min(), outer.min())))
    max_m = float(math.ceil(max(core.max(), outer.max()) - 0.01))

    def quantise(h):
        return np.round((h - min_m) / (max_m - min_m) * 65535.0).astype(np.uint16)

    q_core, q_outer = quantise(core), quantise(outer)
    q_outer[here] = q_core[::4, ::4]
    ft.enforce_core_border_halving(q_core)
    ft.assert_height_invariants(q_core, rolled(q_outer), min_m, max_m)
    return q_core, q_outer, min_m, max_m


# ------------------------------------------------------------------- far land

# The land behind the edge, three times as wide as the map: seen, and flown
# into, but coarse.
FAR_M, FAR_CELL_M, FAR_PIXELS = 3 * OUTER_M, 2_560.0, 1024
FAR_DEM = (
    "https://copernicus-dem-90m.s3.amazonaws.com/Copernicus_DSM_COG_30_{tile}_DEM/"
    "Copernicus_DSM_COG_30_{tile}_DEM.tif"
)
FAR_LATS, FAR_LONS = range(31, 37), range(72, 79)


def like_the_map(tone: np.ndarray, h: np.ndarray, outer_rgb: np.ndarray, outer_f: np.ndarray) -> np.ndarray:
    """Colour of the far land as on the map: at each height as bright and as
    much snow as there, and along the edge the map's own colour, mirrored. The
    two come from pictures of different years and seasons."""
    n = FAR_PIXELS
    texel = FAR_M / n
    size = len(outer_rgb)
    lin = fn.TO_LINEAR[outer_rgb]
    of = lambda a: a @ fn.LUMA
    step = max((len(outer_f) - 1) // size, 1)
    high = outer_f[:-1:step, :-1:step][:size, :size]
    fine = lin.reshape(size, size, 3)
    # Both as means over about the same ground.
    k = max(round(texel / (OUTER_M / size)), 1)
    m = size // k
    fine = fine[: m * k, : m * k].reshape(m, k, m, k, 3).mean(axis=(1, 3))
    s = len(high) / m
    at = (np.arange(m) * s).astype(int)
    high = high[at][:, at]
    out = tone.copy()
    light, seen = of(tone), of(fine)
    bands = np.arange(600.0, 7_400.0, 400.0)
    part = np.linspace(0, 1, 33)
    total = np.zeros((n, n), np.float32)
    mixed = np.zeros_like(tone)
    for mid in bands:
        here = np.abs(high - mid) < 300
        there = np.abs(h - mid) < 400
        if here.sum() < 200:
            # Few places on the map are so high: its highest ground stands for them.
            here = high >= np.sort(high, axis=None)[-200] if mid > 4_000 else here
        if here.sum() < 200 or not there.any():
            continue
        a, b = np.quantile(light[there], part), np.quantile(seen[here], part)
        want = np.interp(light[there], a, b)
        # The hue belongs to that brightness on the map.
        order = np.argsort(seen[here])
        hues = fine[here][order]
        ramp = np.stack([c.mean(0) for c in np.array_split(hues, 16)])
        mids = of(ramp)
        c = np.stack([np.interp(want, mids, ramp[:, q]) for q in range(3)], -1)
        w = np.clip(1 - np.abs(h[there] - mid) / 400, 0, 1)
        mixed[there] += (0.7 * c + 0.3 * tone[there] * (want / np.maximum(light[there], 1e-3))[:, None]) * w[:, None]
        total[there] += w
    good = total > 1e-3
    out[good] = mixed[good] / total[good][:, None]
    # Mirrored at the edge, gone after 24 km.
    c = (np.arange(n) + 0.5) * texel - FAR_M / 2
    half = OUTER_M / 2
    off = np.maximum(np.abs(c) - half, 0)
    back = np.where(np.abs(c) > half, np.sign(c) * (2 * half - np.abs(c)), c)
    px = np.clip(((back + half) / OUTER_M * m).astype(int), 0, m - 1)
    mirror = fine[px][:, px]
    away = np.hypot(off[None, :], off[:, None])
    w = 1 - ft.smoothstep(0.0, 24_000.0, away.astype(np.float32))[..., None]
    return (out * (1 - w) + mirror * w).astype(np.float32)


def far_land(q_outer: np.ndarray, min_m: float, max_m: float, fit: np.ndarray, outer_rgb: np.ndarray, outer_f: np.ndarray):
    """Heights, colour and slopes of the far land. Along the edge of the map
    and inside it the heights are those of the map."""
    done = CACHE / "far_heights.npy"
    n = FAR_PIXELS
    texel = FAR_M / n
    at = (np.arange(2 * n) + 0.5) * texel / 2 - FAR_M / 2
    if done.is_file():
        fine = np.load(done)
    else:
        def one(lat, lon):
            tile = f"N{lat}_00_E{lon:03}_00"
            return unpack_dem(fn.fetch(FAR_DEM.format(tile=tile), {}, f"dem90_{tile}.tif", lambda b: b[:4] == b"II*\0"), 1200)

        tiles = fn.parallel([lambda a=a, b=b: one(a, b) for a in reversed(FAR_LATS) for b in FAR_LONS])
        k = len(FAR_LONS)
        src = np.block([tiles[i * k : (i + 1) * k] for i in range(len(FAR_LATS))])
        # The mean of blocks of 3 x 3 samples, about as wide as the points lie.
        src = src.reshape(len(src) // 3, 3, -1, 3).mean(axis=(1, 3))
        e, c = centre(OUTER_M)
        lon, lat = fn.to_lonlat(*np.meshgrid(e + at, c - at))
        fine = src[((FAR_LATS[-1] + 1 - lat) * 400).astype(int), ((lon - FAR_LONS[0]) * 400).astype(int)].astype(np.float32)
        np.save(done, fine)
    h = fine.reshape(n, 2, n, 2).mean(axis=(1, 3))
    gz, gx = np.gradient(h, texel)
    up = 1.0 / np.sqrt(1.0 + gx * gx + gz * gz)
    slopes = np.dstack([-gx * up, -gz * up, up])
    cells = round(FAR_M / FAR_CELL_M)
    knots = np.linspace(-FAR_M / 2, FAR_M / 2, cells + 1)
    i = np.clip(((knots + FAR_M / 2) / (texel / 2)).astype(int), 2, 2 * n - 3)
    # Ridges must not sink between points so far apart: nearer to the highest
    # ground round each point than to the mean.
    points = np.empty((cells + 1, cells + 1), np.float32)
    r = 3
    for a, y in enumerate(i):
        for b, x in enumerate(i):
            near = fine[max(y - r, 0) : y + r, max(x - r, 0) : x + r]
            points[a, b] = 0.6 * near.mean() + 0.4 * near.max()
    # At its own end it goes down to the plain of the sky.
    rim = np.minimum(np.arange(cells + 1), cells - np.arange(cells + 1))
    rim = ft.smoothstep(0.0, 20.0, np.minimum(rim[None], rim[:, None]).astype(np.float32))
    points = BASE_M + (points - BASE_M) * rim
    q = np.round(np.clip((points - min_m) / (max_m - min_m), 0, 1) * 65535).astype(np.uint16)
    a, step = cells // 3, round(FAR_CELL_M / 80.0)
    q[a : 2 * a + 1, a : 2 * a + 1] = q_outer[::step, ::step]
    ring = np.linspace(-FAR_M / 2, FAR_M / 2, 65)
    e, c = centre(OUTER_M)
    lon, lat = fn.to_lonlat(*np.meshgrid(e + ring, c - ring))
    box = (lon.min(), lat.min(), lon.max(), lat.max())
    raw = fn.fetch(fn.WMS, {
        "service": "WMS", "version": "1.1.1", "request": "GetMap", "layers": "s2cloudless", "styles": "",
        "srs": "EPSG:4326", "bbox": ",".join(f"{v:.6f}" for v in box), "width": "3072", "height": "2560",
        "format": "image/jpeg"}, "s2_far.jpg", lambda b: b[:2] == b"\xff\xd8")  # fmt: skip
    wide = np.array(Image.open(io.BytesIO(raw)).convert("RGB"))
    mid = (np.arange(2 * n) + 0.5) * texel / 2 - FAR_M / 2
    lon, lat = fn.to_lonlat(*np.meshgrid(e + mid, c - mid))
    x = ((lon - box[0]) / (box[2] - box[0]) * wide.shape[1]).astype(int)
    y = ((box[3] - lat) / (box[3] - box[1]) * wide.shape[0]).astype(int)
    lin = fn.TO_LINEAR[wide[y, x]].reshape(n, 2, n, 2, 3).mean(axis=(1, 3))
    tone = rolled_off(graded(fitted(lin, fit)))
    tone = like_the_map(tone, h, outer_rgb, outer_f)
    return q, fn.srgb(tone), np.round((slopes * 0.5 + 0.5) * 255).astype(np.uint8)


# ------------------------------------------------------------------- colours

# Linear light: the veil of the air over the valley taken off, then as bright as
# the other maps, with a little more colour.
VEIL = np.array([0.004, 0.006, 0.012], dtype=np.float32)
GAIN, COLOUR = 1.75, 1.22
# Material in alpha of land that is farmed: the shader draws its plots.
FIELDS = 150
MOWN = np.array([0.090, 0.105, 0.046], dtype=np.float32)
PLAIN_SRGB = (122, 116, 98)
DEEP = np.array([0.016, 0.040, 0.044], dtype=np.float32)
# Nothing below this is snow: pale roofs, gravel and polytunnels are not.
SNOW_LINE_M = 3_300.0
# Conifers grow between these heights, broadleaves and orchards below.
CONIFER_FROM_M, TREES_TO_M = 2_050.0, 3_700.0


def graded(lin: np.ndarray) -> np.ndarray:
    """Colours of the scene as the game shows them."""
    out = np.maximum(lin - VEIL, 0.002) * GAIN
    grey = (out @ fn.LUMA)[..., None]
    out = np.maximum(grey + (out - grey) * COLOUR, 0.001)
    green = out[..., 1]
    # What lies in shade is bluer in the scene than it is.
    out[..., 0] = np.maximum(out[..., 0], 0.58 * green)
    out[..., 2] = np.clip(out[..., 2], 0.34 * green, np.maximum(0.60 * green, 0.92 * out[..., 0]))
    return out


def rolled_off(out: np.ndarray) -> np.ndarray:
    """Softens what is brighter than paint can be, in place."""
    high = out > 0.38
    out[high] = 0.38 + 0.34 * np.tanh((out[high] - 0.38) / 0.34)
    return out


def paint(rgb, g: fn.Ground, h: np.ndarray, extent_m: float):
    """Colour with material in alpha, and land use. `h` are final heights."""
    texel = extent_m / AN
    t = fn.on_texels(h)
    gz, gx = np.gradient(h, extent_m / (HN - 1))
    ny = fn.on_texels((1.0 / np.sqrt(gx * gx + gz * gz + 1.0)).astype(np.float32))
    steep = 1.0 - ny
    cover = g.cover
    # Shade on a mountain side passes for water in the land cover.
    water = (g.lake() | g.stream) & (steep < 0.012)
    cover = np.where((g.lake() | g.stream) & ~water, fn.BARE, cover)

    lin = rgb
    luma = lin @ fn.LUMA
    pale = lin.min(axis=2) / np.maximum(lin.max(axis=2), 1e-4)
    line = SNOW_LINE_M + 160.0 * fn.noise(AN, (150, 420, 1100), 9)
    white = (luma > np.where(cover == fn.ICE, 0.24, 0.36)) & (pale > 0.55)
    snow = ~water & white & (t > line)
    tree = ~water & ~snow & (cover == fn.TREE) & (t < TREES_TO_M)
    open_low = (t < 2_300.0) & (steep < 0.05)
    grass = ~water & ~snow & np.isin(cover, (fn.GRASS, fn.CROP, fn.WETLAND, fn.SHRUB))
    rock = ~water & ~snow & (
        (cover == fn.BARE) | (cover == fn.ICE) | (cover == fn.MOSS)
        | (~tree & (cover != fn.BUILT) & ((steep > 0.16) | (t > 4_100.0)))
    )  # fmt: skip

    out = graded(lin)
    green = out[..., 1]
    # Woods on shaded slopes come out as pale as grass.
    pale_wood = tree & (green > 0.075)
    out[pale_wood] *= (0.075 / green[pale_wood])[:, None] ** 0.7

    # High rock is grey. Left as warm as in the mosaic, the game takes it for
    # dry grass.
    high = (0.35 * ft.smoothstep(2_700.0, 3_700.0, t) * ~tree)[..., None]
    stone = (out @ fn.LUMA)[..., None] * np.array([1.05, 0.99, 0.93], dtype=np.float32)
    out += (stone - out) * high
    bald = ~tree & (t > 3_000.0)
    out[..., 1][bald] = np.minimum(out[..., 1], 0.52 * (out[..., 0] + out[..., 2]))[bald]

    x, z = grid(extent_m, AN, True)
    near = fn.beside_base(*fn.runway_space(x, z))
    # The real aprons round the runway go: the game builds its own base.
    mown = 0.92 * (1.0 - ft.smoothstep(150.0, 420.0, near + 110.0 * fn.noise(AN, (700, 1700), 5)))
    old = beside_old_aprons(*fn.runway_space(x, z))
    mown = np.maximum(mown, 0.96 * (1.0 - ft.smoothstep(30.0, 190.0, old + 70.0 * fn.noise(AN, (700, 1700), 5))))
    mottle = 0.85 + 0.30 * fn.noise(AN, (260, 900, 2048), 3)
    out += (MOWN * mottle[..., None] - out) * mown.astype(np.float32)[..., None]
    # Roll off instead of clipping, and let snow be white.
    rolled_off(out)
    light = np.clip(luma / 0.75, 0.55, 1.0)[..., None]
    out[snow] = (out * 0.25 + np.array([0.82, 0.85, 0.89], dtype=np.float32) * light * 0.75)[snow]
    # Lakes keep the colour they have, glacier lakes turquoise.
    tarn = lin * 1.1 + ((lin * 1.1) @ fn.LUMA)[..., None] * 0.3
    out = np.where(water[..., None], DEEP * 0.45 + tarn * 0.55, out)

    lu = np.full((AN, AN), fn.SCRUB, dtype=np.uint8)
    low = grass & open_low
    lu[low] = np.where(luma > 0.055, fn.PASTURE, fn.MEADOW)[low]
    lu[low & (cover == fn.CROP)] = fn.BARLEY
    lu[~water & (cover == fn.BUILT)] = fn.VILLAGE
    lu[tree] = np.where(t + 220.0 * fn.noise(AN, (200, 700), 4) > CONIFER_FROM_M, fn.CONIFER, fn.DECIDUOUS)[tree]
    lu[rock | snow] = fn.ROCK
    lu[water] = fn.LU_WATER

    alpha = np.full((AN, AN), 128, dtype=np.uint8)
    alpha[low & (t < 1_900.0) & np.isin(cover, (fn.CROP, fn.GRASS))] = FIELDS
    alpha[rock] = 64
    alpha[snow] = 200
    alpha[tree] = 255
    alpha[water] = 0
    base = near < 150.0
    lu[base] = fn.PASTURE
    alpha[base] = 128
    rgba = np.empty((AN, AN, 4), dtype=np.uint8)
    rgba[..., :3] = fn.srgb(out)
    rgba[..., 3] = alpha
    print(f"      {texel:.0f} m: water {water.mean():.1%}, snow {snow.mean():.1%}, trees {tree.mean():.1%}, "
          f"rock {rock.mean():.1%}, built {(lu == fn.VILLAGE).mean():.1%}")  # fmt: skip
    return rgba, lu


def blend_core_colour(core: np.ndarray, outer: np.ndarray) -> None:
    """Eases the last kilometre of the core's colour into the outer map."""
    outer = rolled(outer)
    a, b = AN * 3 // 8, AN * 5 // 8
    c = np.minimum(np.arange(AN) + 0.5, AN - np.arange(AN) - 0.5) * CORE_M / AN
    w = ft.smoothstep(0.0, ft.CORE_TEX_BLEND_M, np.minimum(c[None, :], c[:, None]))
    for k in range(4):
        table = fn.TO_LINEAR if k < 3 else np.arange(256, dtype=np.float32)
        mix = fn.resample(table[outer[a:b, a:b, k]], AN) * (1 - w) + table[core[..., k]] * w
        core[..., k] = fn.srgb(mix) if k < 3 else np.round(mix)


# The apron of the airliners, across and along the runway (from OpenStreetMap).
CIVIL_APRON = [  # fmt: skip
    (-440.0, -1790.0), (-438.0, -1772.0), (-410.0, -1773.0), (-410.0, -1746.0), (-436.0, -1744.0),
    (-427.0, -1570.0), (-377.0, -1570.0), (-376.0, -1590.0), (-335.0, -1588.0), (-262.0, -1702.0),
    (-241.0, -1686.0), (-234.0, -1690.0), (-221.0, -1686.0), (-196.0, -1710.0), (-192.0, -1729.0),
    (-202.0, -1738.0), (-128.0, -1912.0), (-150.0, -1952.0), (-221.0, -2126.0), (-284.0, -2124.0),
    (-304.0, -2050.0), (-315.0, -2042.0), (-342.0, -2048.0), (-350.0, -2034.0), (-324.0, -2002.0),
    (-310.0, -1954.0), (-310.0, -1927.0), (-320.0, -1889.0), (-340.0, -1860.0), (-369.0, -1836.0),
    (-427.0, -1818.0), (-426.0, -1792.0),
]


def paint_airport(a: np.ndarray, extent_m: float, cx: float, cz: float) -> None:
    """The pavement of `Layout::Srinagar` (`airfield.rs`) for the view from
    afar; a test there compares the numbers."""
    fine = 4
    texel = extent_m / len(a)
    h = math.radians(HEADING)
    n = math.ceil(5_600.0 / texel)
    i0, j0 = (round((v + extent_m / 2) / texel) - n // 2 for v in (cx, cz))

    def at(p):
        across, along = p
        x = cx + math.cos(h) * across + math.sin(h) * along
        z = cz + math.sin(h) * across - math.cos(h) * along
        return ((x + extent_m / 2) / texel - i0) * fine, ((z + extent_m / 2) / texel - j0) * fine

    def box(a0, a1, l0, l1):
        return [(a0, l0), (a1, l0), (a1, l1), (a0, l1)]

    def part(shapes):
        im = Image.new("L", (n * fine, n * fine))
        draw = ImageDraw.Draw(im)
        for s in shapes:
            draw.polygon([at(p) for p in s], fill=255)
        return np.asarray(im.resize((n, n), Image.BOX), np.float32)[..., None] / 255.0

    half = RUNWAY_LEN_M / 2
    links = ((-1_787.0, 40.0), (-737.0, 16.0), (-39.0, 14.0), (1_108.0, 14.0), (1_387.0, 14.0), (1_750.0, 40.0))
    concrete = [box(99.0, 123.0, -2_080.0, 1_790.0), box(121.0, 201.0, -359.0, 281.0), CIVIL_APRON]
    concrete += [box(0.0, 111.0, at_m - w, at_m + w) for at_m, w in links]
    for (a0, l0), (a1, l1) in (((0.0, -1_665.0), (-182.0, -1_783.0)), ((0.0, -1_757.0), (-138.0, -1_884.0))):
        long = math.hypot(a1 - a0, l1 - l0)
        sa, sl = -(l1 - l0) / long * 22.5, (a1 - a0) / long * 22.5
        concrete.append([(a0 + sa, l0 + sl), (a1 + sa, l1 + sl), (a1 - sa, l1 - sl), (a0 - sa, l0 - sl)])
    here = a[j0 : j0 + n, i0 : i0 + n]
    rgb = here[..., :3].astype(np.float32)
    for shapes, tone, much in (
        ([box(201.0, 428.0, -475.0, 505.0)], (126.0, 116.0, 100.0), 0.72),
        (concrete, (154.0, 152.0, 146.0), 1.0),
        ([box(-22.5, 22.5, -half, half)], (54.0, 56.0, 60.0), 1.0),
    ):
        w = part(shapes) * much
        rgb += (np.array(tone, np.float32) - rgb) * w
        here[..., 3][w[..., 0] > 0.4] = 128
    here[..., :3] = np.round(rgb).astype(np.uint8)


# -------------------------------------------------------------------- output


def write_ron(path: pathlib.Path, min_m: float, max_m: float) -> None:
    (x, z), (sx, salt, sz, shdg, speed) = RUNWAY_XZ, START
    ce, cn = CENTRE_E, CENTRE_N
    half, far = CORE_M / 2, OUTER_M / 2
    plain = ", ".join(str(c) for c in PLAIN_SRGB)
    classes = {
        "Pasture": (106, 120, 72), "Meadow": (88, 110, 62), "Wheat": (154, 142, 102), "Barley": (132, 136, 84),
        "Ploughed": (120, 100, 78), "Fallow": (136, 124, 92), "RootCrop": (82, 102, 62), "Hedgerow": (58, 74, 46),
        "Deciduous": (68, 88, 50), "Conifer": (44, 62, 44), "Scrub": (118, 112, 84), "Rock": (132, 126, 116),
        "Orchard": (78, 98, 58), "Village": (136, 124, 114), "Road": (100, 96, 90), "Water": (30, 54, 58),
    }  # fmt: skip
    styles = "\n".join(
        f"            {name}: ClassStyle(albedo: ({r}, {g}, {b}), variation: 0.08, mottle: 0.12),"
        for name, (r, g, b) in classes.items()
    )
    path.write_text(f"""TerrainDesc(
    name: "Himalayas",
    provenance: "Kashmir valley and the high range east of it, EPSG:32643, core {ce - half:.0f}..{ce + half:.0f} E, {cn - half:.0f}..{cn + half:.0f} N, outer {ce + SHIFT_M - far:.0f}..{ce + SHIFT_M + far:.0f} E, {cn - far:.0f}..{cn + far:.0f} N. Heights: produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved. The organisations in charge of the Copernicus programme by law or by delegation do not incur any liability for any use of the Copernicus WorldDEM-30. Colour: nine Sentinel-2 scenes of 19 September 2022, contains modified Copernicus Sentinel data 2022; under a few clouds and behind the edge EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016), CC BY 4.0. Land cover: © ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium, CC BY 4.0. Beacon, length and height of the runway: OurAirports, public domain. All changed: levelled, smoothed where level, recoloured, two summits raised to their published heights. Roads, railway and streams (ways.png), line of the runway and civil side of the airport: © OpenStreetMap contributors, ODbL 1.0. Buildings (houses.bin): Microsoft Global ML Building Footprints and, for the bridges, © OpenStreetMap contributors, ODbL 1.0; heights, walls and roofs are invented. The base beside the airport is invented. Baked by scripts/fetch_himalayas.py.",
    heightfield: HeightfieldDesc(
        file: "height.png",
        spacing_m: 20.0,
        min_m: {min_m:.1f},
        max_m: {max_m:.1f},
    ),
    land_use_file: "landuse.png",
    albedo_file: Some("albedo.png"),
    surface_file: Some("normal_ao.png"),
    detail_file: Some("detail.png"),
    outer: Some(OuterTerrainDesc(
        heightfield: HeightfieldDesc(
            file: "outer_height.png",
            spacing_m: 80.0,
            min_m: {min_m:.1f},
            max_m: {max_m:.1f},
        ),
        land_use_file: "outer_landuse.png",
        albedo_file: Some("outer_albedo.png"),
        surface_file: Some("outer_normal_ao.png"),
        // So that the airport and the summit of Nun fit on one map.
        center_x_m: {SHIFT_M:.1f},
    )),
    // Real but coarse land behind the edge of the map.
    far: Some(FarLandDesc(
        heightfield: HeightfieldDesc(
            file: "far_height.png",
            spacing_m: {FAR_CELL_M:.1f},
            min_m: {min_m:.1f},
            max_m: {max_m:.1f},
        ),
        color_file: "far_color.png",
        normal_file: "far_normal.png",
    )),
    base_level_m: {BASE_M:.1f},
    // Fair-weather clouds begin 350 m above this, 3.6 km over the airport. The
    // highest summits stand among them.
    clouds_over_m: Some({CLOUDS_OVER_M:.1f}),
    edge_blend_m: {EDGE_M:.1f},
    free_flight: FreeFlightStart(
        x_m: {sx:.1f},
        altitude_m: {salt:.1f},
        z_m: {sz:.1f},
        heading_deg: {shdg:.1f},
        speed_mps: {speed:.1f},
    ),
    sky: HighMountain,
    location: (latitude_deg: 34.0, longitude_deg: 74.8, utc_offset_h: 5.5),
    airfields: [
        AirfieldDesc(
            name: "Srinagar Airport (RWY 13/31)",
            center_x_m: {x:.1f},
            center_z_m: {z:.1f},
            elevation_m: {RUNWAY_ELEV_M:.1f},
            heading_deg: {HEADING:.2f},
            number: Some(13),
            length_m: {RUNWAY_LEN_M:.1f},
            width_m: {RUNWAY_WID_M:.1f},
            layout: Srinagar,
            // The ident and channel of the published VOR-DME (OurAirports).
            // The landing system is made up: sources do not agree on it.
            beacons: Some((ident: "SNG", tacan: 106, ils: (11030, 11190))),
        ),
    ],
    palette: LandPalette(
        classes: {{
{styles}
        }},
        distant_plain: ({plain}),
    ),
)
""", encoding="utf-8")


def bake(out: pathlib.Path, preview: pathlib.Path | None) -> None:
    t0 = time.time()

    def say(text: str) -> None:
        print(f"[{time.time() - t0:5.0f} s] {text}", flush=True)

    out.mkdir(parents=True, exist_ok=True)
    say("Sources")
    src = gather()

    say("Lakes and land")
    core_g, outer_g = fn.parallel([
        lambda: fn.Ground(src["core_h"], src["core_c"], src["core_w"], 60),
        lambda: fn.Ground(src["outer_h"], src["outer_c"], src["outer_w"], 12),
    ])  # fmt: skip
    for g, share in ((core_g, src["core_w"]), (outer_g, src["outer_w"])):
        # Rivers fall all the way, so they are water without a level.
        g.stream = (share >= 128) & ~g.lake()

    say("Heights")
    core_h = fn.core_heights(core_g)
    outer_h = fn.outer_heights(outer_g)
    raise_summits(outer_h)
    q_core, q_outer, min_m, max_m = join(core_h, outer_h)
    step = (max_m - min_m) / 65535.0
    core_f = q_core.astype(np.float32) * step + min_m
    outer_f = q_outer.astype(np.float32) * step + min_m
    fn.save_heights(out / "height.png", q_core)
    fn.save_heights(out / "outer_height.png", q_outer)

    say("Slopes and sky light")
    surf = fn.parallel([
        lambda: ft.compute_normals_and_ao(core_f, 20.0, [1, 2, 3, 5, 7, 10, 14, 20, 28, 38, 52, 70, 96]),
        lambda: ft.compute_normals_and_ao(outer_f, 80.0, [1, 2, 3, 4, 6, 9, 13, 19, 28]),
    ])  # fmt: skip

    say("Colours")
    (outer_a, outer_lu), (core_a, core_lu) = fn.parallel([
        lambda: paint(src["outer_rgb"], outer_g, outer_f, OUTER_M),
        lambda: paint(src["core_rgb"], core_g, core_f, CORE_M),
    ])  # fmt: skip
    # Only for the slopes: a tiny picture stands in for the colours.
    ft.blend_core_maps_to_outer(
        np.zeros((8, 8, 4), np.uint8), rolled(outer_a), surf[0], rolled(surf[1]), ft.CORE_TEX_BLEND_M)  # fmt: skip
    blend_core_colour(core_a, outer_a)
    x, z = RUNWAY_XZ
    for a, extent, shift in ((core_a, CORE_M, 0.0), (outer_a, OUTER_M, SHIFT_M)):
        paint_airport(a, extent, x - shift, z)

    say("Far land")
    far_q, far_rgb, far_slopes = far_land(q_outer, min_m, max_m, src["fit"], outer_a[..., :3], outer_f)
    Image.frombytes("I;16", far_q.shape, far_q.tobytes()).save(out / "far_height.png", compress_level=6)

    say("Files")
    images = {
        "normal_ao.png": surf[0], "outer_normal_ao.png": surf[1],
        "albedo.png": core_a, "outer_albedo.png": outer_a,
        "far_color.png": far_rgb, "far_normal.png": far_slopes,
        "landuse.png": core_lu, "outer_landuse.png": outer_lu,
    }  # fmt: skip
    fn.parallel([
        lambda name=name, a=a: Image.fromarray(a).save(out / name, compress_level=6)
        for name, a in images.items()
    ])  # fmt: skip
    (out / "detail.png").write_bytes(pathlib.Path("data/terrain/sierra/detail.png").read_bytes())
    write_ron(out / "terrain.ron", min_m, max_m)
    # The houses of the last run of that script stay free of trees.
    import fetch_kashmir_houses

    fetch_kashmir_houses.mark_ground(out)

    if preview is not None:
        preview.mkdir(parents=True, exist_ok=True)
        ft.render_shaded_preview(outer_a, surf[1], 1400).save(preview / "outer.png")
        ft.render_shaded_preview(core_a, surf[0], 1400).save(preview / "core.png")
        colours = np.zeros((16, 3), dtype=np.uint8) + 255
        for k, c in {
            0: (150, 200, 90), 1: (110, 180, 70), 3: (220, 200, 90), 8: (70, 150, 60), 9: (20, 80, 40),
            10: (190, 175, 145), 11: (135, 135, 140), 13: (200, 60, 60), 15: (30, 100, 220),
        }.items():  # fmt: skip
            colours[k] = c
        for name, lu in (("outer", outer_lu), ("core", core_lu)):
            Image.fromarray(colours[lu[::4, ::4]]).save(preview / f"{name}_landuse.png")
    size = sum(f.stat().st_size for f in out.iterdir()) / 1e6
    say(f"Done: {out}, {size:.1f} MB, heights {min_m:.0f}..{max_m:.0f} m")


def draw_heights(terrain: pathlib.Path, out: pathlib.Path) -> None:
    """A small picture of the baked heights, north up, lit from the north-west."""
    ron = (terrain / "terrain.ron").read_text()
    low, high = (float(re.search(rf"{k}: ([\d.]+)", ron)[1]) for k in ("min_m", "max_m"))
    q = np.asarray(Image.open(terrain / "outer_height.png")).astype(np.float32)
    h = (low + q / 65535.0 * (high - low))[::2, ::2]
    gz, gx = np.gradient(h, OUTER_M / (len(h) - 1))
    light = np.clip(0.6 + 0.5 * (gx + gz) / np.sqrt(1 + gx * gx + gz * gz), 0, 1.2)
    at = [1_500.0, 2_600.0, 4_300.0, 5_200.0]
    tones = [(60, 110, 70), (150, 140, 95), (130, 110, 95), (235, 235, 240)]
    rgb = np.stack([np.interp(h, at, [t[c] for t in tones]) * light for c in range(3)], -1)
    Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8)).save(out, quality=86, optimize=True)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--out", type=pathlib.Path, default=pathlib.Path("data/terrain/himalayas"))
    p.add_argument("--preview", type=pathlib.Path, help="directory for pictures to look at")
    p.add_argument("--heights", type=pathlib.Path, help="only draw the baked heights to this file")
    args = p.parse_args()
    if args.heights:
        draw_heights(args.out, args.heights)
        return
    bake(args.out, args.preview)


if __name__ == "__main__":
    main()
