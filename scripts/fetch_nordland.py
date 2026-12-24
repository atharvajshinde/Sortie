#!/usr/bin/env python3
"""Offline fetcher and baker of "Nordland", the coast of Norway around Bodø.

Needs only numpy, Pillow and requests. Raw downloads are cached under
`.cache/terrain/nordland/`, so a second run is offline. Sources:
  - Heights: Kartverket NHM DTM, WCS in EPSG:25833 (CC BY 4.0)
  - Colour: EOX Sentinel-2 cloudless 2016, WMS layer `s2cloudless` (CC BY 4.0).
    Later years of that mosaic are non-commercial and must not be used.
  - Land cover and water: ESA WorldCover 2021 v200 (CC BY 4.0)
  - Close-up detail: `detail.png` of the Sierra map (Poly Haven, CC0)

The file set, the sizes and the border rules are those of
`scripts/fetch_terrain.py`, whose functions are used where they fit. What
differs: the sea is exactly 0 m, which is also height sample 0, and land that
reaches the edge of the map goes down to an invented shore there, because
beyond the map there is only sea.

    python3 scripts/fetch_nordland.py --preview .scratch/norway/preview
    python3 scripts/fetch_nordland.py --self-test
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import io
import math
import pathlib
import struct
import sys
import time
import zlib

import numpy as np
import requests
from PIL import Image

import fetch_terrain as ft

WCS = "https://wcs.geonorge.no/skwms1/wcs.hoyde-dtm-nhm-25833"
WMS = "https://tiles.maps.eox.at/wms"
WORLDCOVER = (
    "https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/map/"
    "ESA_WorldCover_10m_2021_v200_{tile}_Map.tif"
)
CACHE = pathlib.Path(".cache/terrain/nordland")

# Centre of the map, UTM zone 33N (EPSG:25833).
CENTRE_E = 470_000.0
CENTRE_N = 7_473_000.0
CORE_M = ft.CORE_EXTENT_M
OUTER_M = ft.OUTER_EXTENT_M
HN = ft.HEIGHT_SIZE
AN = ft.ALBEDO_SIZE

# Runway: x, z, elevation, heading, length, width. Missions depend on it. Of
# all places on the flat land at Bodø this one is dry under the whole base,
# needs the least levelling (1.7 m on average) and leaves 12 m or more under a
# 3 degree approach to either end.
RUNWAY = (3_600.0, 11_150.0, 12.6, 73.0, 3_000.0, 45.0)
# Ends of the real runway in world metres; it is painted over with grass.
OLD_RUNWAY = ((420.0, 11_930.0), (4_100.0, 11_200.0))
# Free flight: x, altitude, z, heading, speed.
START = (6_000.0, 800.0, 2_500.0, 38.0, 250.0)

# Lowest dry ground, so that no land shares the height of the sea.
SHORE_M = 0.6
# Land goes down to the invented shore over this width at the map's edge.
EDGE_M = ft.OUTER_EDGE_BLEND_M

# WorldCover classes.
TREE, SHRUB, GRASS, CROP, BUILT, BARE, ICE, WATER, WETLAND, MOSS = (
    10, 20, 30, 40, 50, 60, 70, 80, 90, 100)  # fmt: skip
# Sortie land-use codes (crates/sortie-terrain/src/landuse.rs).
PASTURE, MEADOW, BARLEY, FALLOW, DECIDUOUS, CONIFER, SCRUB, ROCK, VILLAGE, LU_WATER = (
    0, 1, 3, 5, 8, 9, 10, 11, 13, 15)  # fmt: skip


# ---------------------------------------------------------------- projection

_F = 1.0 / 298.257222101  # GRS80
_A = 6_378_137.0
_N = _F / (2.0 - _F)
_RECT = _A / (1.0 + _N) * (1.0 + _N**2 / 4.0 + _N**4 / 64.0)
_ALPHA = (
    _N / 2 - 2 * _N**2 / 3 + 5 * _N**3 / 16,
    13 * _N**2 / 48 - 3 * _N**3 / 5,
    61 * _N**3 / 240,
)
_BETA = (
    _N / 2 - 2 * _N**2 / 3 + 37 * _N**3 / 96,
    _N**2 / 48 + _N**3 / 15,
    17 * _N**3 / 480,
)
_DELTA = (
    2 * _N - 2 * _N**2 / 3 - 2 * _N**3,
    7 * _N**2 / 3 - 8 * _N**3 / 5,
    56 * _N**3 / 15,
)
_K0, _E0, _LON0 = 0.9996, 500_000.0, math.radians(15.0)


def to_utm(lon_deg, lat_deg):
    """Longitude and latitude to easting and northing (Krüger's series)."""
    lat, dlon = np.radians(lat_deg), np.radians(lon_deg) - _LON0
    e = 2.0 * math.sqrt(_N) / (1.0 + _N)
    t = np.sinh(np.arctanh(np.sin(lat)) - e * np.arctanh(e * np.sin(lat)))
    xi, eta = np.arctan2(t, np.cos(dlon)), np.arctanh(np.sin(dlon) / np.sqrt(1.0 + t * t))
    x, y = eta, xi
    for j, a in enumerate(_ALPHA, 1):
        x = x + a * np.cos(2 * j * xi) * np.sinh(2 * j * eta)
        y = y + a * np.sin(2 * j * xi) * np.cosh(2 * j * eta)
    return _E0 + _K0 * _RECT * x, _K0 * _RECT * y


def to_lonlat(east, north):
    """Easting and northing to longitude and latitude in degrees."""
    xi = np.asarray(north, dtype=np.float64) / (_K0 * _RECT)
    eta = (np.asarray(east, dtype=np.float64) - _E0) / (_K0 * _RECT)
    x, y = eta, xi
    for j, b in enumerate(_BETA, 1):
        x = x - b * np.cos(2 * j * xi) * np.sinh(2 * j * eta)
        y = y - b * np.sin(2 * j * xi) * np.cosh(2 * j * eta)
    chi = np.arcsin(np.sin(y) / np.cosh(x))
    lat = chi
    for j, d in enumerate(_DELTA, 1):
        lat = lat + d * np.sin(2 * j * chi)
    return np.degrees(_LON0 + np.arctan2(np.sinh(x), np.cos(y))), np.degrees(lat)


def self_test() -> None:
    """Compares the projection with Kartverket's own transformation service
    (ws.geonorge.no/transformering, EPSG:4258 to 25833, asked 2026-12-24)."""
    for lon, lat, e, n in [
        (14.365, 67.269, 472619.0832467479, 7461507.928529005),
        (12.3, 66.6, 380372.428748826, 7389377.825067046),
        (16.2, 68.05, 550054.853314444, 7548925.067987042),
        (15.0, 67.0, 500000.0, 7431380.10436739),
    ]:
        pe, pn = to_utm(lon, lat)
        blon, blat = to_lonlat(e, n)
        err = math.hypot(pe - e, pn - n)
        be, bn = to_utm(blon, blat)
        back = math.hypot(be - e, bn - n)
        assert err < 0.01 and back < 0.01, (lon, lat, err, back)
        print(f"      Projection {lon} E {lat} N: off by {err * 1000:.2f} mm, back {back * 1000:.2f} mm")


# ----------------------------------------------------------------- downloads


def fetch(url: str, params: dict[str, str], name: str, good) -> bytes:
    """Downloads once into the cache; `good` says whether bytes are usable."""
    CACHE.mkdir(parents=True, exist_ok=True)
    sig = hashlib.sha256(repr((url, sorted(params.items()))).encode()).hexdigest()[:12]
    path = CACHE / f"{name}_{sig}"
    if path.is_file():
        return path.read_bytes()
    last = ""
    for attempt in range(6):
        try:
            r = requests.get(url, params=params, timeout=120)
            if r.status_code == 200 and good(r.content):
                tmp = path.with_name(path.name + ".tmp")
                tmp.write_bytes(r.content)
                tmp.replace(path)
                return r.content
            last = f"HTTP {r.status_code}, {r.content[:120]!r}"
        except requests.RequestException as exc:
            last = str(exc)
        time.sleep(2.0 * (attempt + 1))
    raise RuntimeError(f"{name}: {last}")


def parallel(jobs):
    """Runs a few downloads at a time and gives the results in order."""
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        return list(pool.map(lambda job: job(), jobs))


class Tiff:
    """A tiled little-endian TIFF with one band. Pillow reads the header's
    bytes as data where a sparse file has no tile, so this is done here."""

    TYPES = {1: "B", 3: "H", 4: "I", 12: "d", 16: "Q"}

    def __init__(self, raw: bytes):
        assert raw[:4] == b"II*\0", "not a classic little-endian TIFF"
        self.raw = raw
        (at,) = struct.unpack_from("<I", raw, 4)
        (count,) = struct.unpack_from("<H", raw, at)
        tags = {}
        for k in range(count):
            tag, kind, n = struct.unpack_from("<HHI", raw, at + 2 + 12 * k)
            if kind not in self.TYPES:
                continue
            fmt = f"<{n}{self.TYPES[kind]}"
            where = at + 10 + 12 * k
            if struct.calcsize(fmt) > 4:
                (where,) = struct.unpack_from("<I", raw, where)
            tags[tag] = struct.unpack_from(fmt, raw, where)
        self.width, self.height = tags[256][0], tags[257][0]
        self.tile_w, self.tile_h = tags[322][0], tags[323][0]
        self.offsets, self.sizes = tags[324], tags[325]
        self.deflate = {1: False, 8: True}[tags[259][0]]
        assert tags.get(317, (1,))[0] == 1, "predictor"
        self.dtype = {(8, 1): "u1", (32, 3): "<f4"}[(tags[258][0], tags.get(339, (1,))[0])]
        self.across = -(-self.width // self.tile_w)

    def tile(self, k: int) -> np.ndarray | None:
        """Tile `k`, or None where the file is sparse."""
        if self.offsets[k] == 0 or self.sizes[k] == 0:
            return None
        data = self.raw[self.offsets[k] : self.offsets[k] + self.sizes[k]]
        if self.deflate:
            data = zlib.decompress(data)
        return np.frombuffer(data, self.dtype).reshape(self.tile_h, self.tile_w)

    def image(self, empty: float) -> np.ndarray:
        out = np.full((self.height, self.width), empty, dtype=self.dtype)
        for k in range(len(self.offsets)):
            t = self.tile(k)
            if t is not None:
                y, x = (k // self.across) * self.tile_h, (k % self.across) * self.tile_w
                part = out[y : y + self.tile_h, x : x + self.tile_w]
                part[:] = t[: part.shape[0], : part.shape[1]]
        return out


def heights(extent_m: float, size: int, tiles: int, tag: str) -> np.ndarray:
    """Heights at `size` x `size` points from edge to edge of the square, row
    0 = north. NaN where Kartverket has none (open sea and Sweden)."""
    step = extent_m / (size - 1)
    west, north = CENTRE_E - extent_m / 2, CENTRE_N + extent_m / 2
    edges = np.linspace(0, size, tiles + 1, dtype=int)
    out = np.empty((size, size), dtype=np.float32)

    def job(tx: int, ty: int):
        x0, x1, y0, y1 = edges[tx], edges[tx + 1], edges[ty], edges[ty + 1]
        # Pixel centres on the points.
        box = (
            west + (x0 - 0.5) * step,
            north - (y1 - 0.5) * step,
            west + (x1 - 0.5) * step,
            north - (y0 - 0.5) * step,
        )
        params = {
            "service": "WCS", "version": "1.0.0", "request": "GetCoverage",
            "coverage": "nhm_dtm_topo_25833", "crs": "EPSG:25833",
            "bbox": ",".join(f"{v:.3f}" for v in box),
            "width": str(x1 - x0), "height": str(y1 - y0), "format": "GeoTIFF",
        }  # fmt: skip
        raw = fetch(WCS, params, f"dtm_{tag}_{tx}_{ty}.tif", lambda b: b[:4] == b"II*\0")
        out[y0:y1, x0:x1] = Tiff(raw).image(np.nan)

    parallel([lambda tx=tx, ty=ty: job(tx, ty) for ty in range(tiles) for tx in range(tiles)])
    out[~((out > -100.0) & (out < 2500.0))] = np.nan
    return out


def lonlat_rows(extent_m: float, size: int, rows: slice) -> tuple[np.ndarray, np.ndarray]:
    """Longitude and latitude of pixel centres, bilinear between exact points
    1.28 km apart or less, which is right to 0.1 m."""
    knots = 129
    at = np.linspace(-extent_m / 2, extent_m / 2, knots)
    lon, lat = to_lonlat(*np.meshgrid(CENTRE_E + at, CENTRE_N - at))
    p = (np.arange(size) + 0.5) / size * (knots - 1)
    i = np.minimum(p.astype(int), knots - 2)
    f = p - i
    j, g = i[rows], f[rows][:, None]

    def blend(a):
        line = a[j] * (1 - g) + a[j + 1] * g
        return line[:, i] * (1 - f) + line[:, i + 1] * f

    return blend(lon), blend(lat)


def satellite(extent_m: float, tag: str) -> np.ndarray:
    """Sentinel-2 colour at AN x AN pixels, row 0 = north."""
    texel = extent_m / AN
    dlat = texel / 111_500.0
    dlon = dlat / math.cos(math.radians(67.35))
    ring = np.linspace(-extent_m / 2, extent_m / 2, 65)
    lon, lat = to_lonlat(*np.meshgrid(CENTRE_E + ring, CENTRE_N - ring))
    lon0, lat1 = lon.min() - 4 * dlon, lat.max() + 4 * dlat
    nx = math.ceil((lon.max() + 4 * dlon - lon0) / dlon / 1024)
    ny = math.ceil((lat1 - lat.min() + 4 * dlat) / dlat / 1024)
    mosaic = np.empty((ny * 1024, nx * 1024, 3), dtype=np.uint8)

    def job(tx: int, ty: int):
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
        raw = fetch(WMS, params, f"s2_{tag}_{tx}_{ty}.jpg", lambda b: b[:2] == b"\xff\xd8")
        img = Image.open(io.BytesIO(raw)).convert("RGB")
        mosaic[ty * 1024 : (ty + 1) * 1024, tx * 1024 : (tx + 1) * 1024] = np.array(img)

    parallel([lambda tx=tx, ty=ty: job(tx, ty) for ty in range(ny) for tx in range(nx)])
    out = np.empty((AN, AN, 3), dtype=np.uint8)
    for y in range(0, AN, 256):
        lon, lat = lonlat_rows(extent_m, AN, slice(y, y + 256))
        px, py = (lon - lon0) / dlon - 0.5, (lat1 - lat) / dlat - 0.5
        ix, iy = px.astype(np.int32), py.astype(np.int32)
        fx, fy = (px - ix)[..., None].astype(np.float32), (py - iy)[..., None].astype(np.float32)
        top = mosaic[iy, ix] * (1 - fx) + mosaic[iy, ix + 1] * fx
        low = mosaic[iy + 1, ix] * (1 - fx) + mosaic[iy + 1, ix + 1] * fx
        out[y : y + 256] = np.round(top * (1 - fy) + low * fy)
    return out


def land_cover(extent_m: float, tag: str, fine: int) -> tuple[np.ndarray, np.ndarray]:
    """The commonest dry WorldCover class (0 = none) and the share of water
    (0..255) of every texel, from `fine` x `fine` points in it."""
    done = CACHE / f"cover_{tag}_{fine}.npy"
    if done.is_file():
        both = np.load(done)
        return both[0], both[1]
    raw = parallel([
        lambda tile=tile: fetch(
            WORLDCOVER.format(tile=tile), {}, f"worldcover_{tile}.tif", lambda b: b[:4] == b"II*\0"
        )
        for tile in ("N66E012", "N66E015")
    ])  # fmt: skip
    tiffs = [Tiff(r) for r in raw]
    lut = np.zeros(256, dtype=np.uint8)
    codes = (TREE, SHRUB, GRASS, CROP, BUILT, BARE, ICE, WETLAND, MOSS)
    lut[list(codes)] = np.arange(1, len(codes) + 1)
    lut[WATER] = 10
    both = np.empty((2, AN, AN), dtype=np.uint8)

    def band(y: int):
        lon, lat = lonlat_rows(extent_m, AN * fine, slice(y * fine, (y + 64) * fine))
        px = np.floor((lon - 12.0) * 12_000.0).astype(np.int32)
        py = np.floor((69.0 - lat) * 12_000.0).astype(np.int32)
        key = (py // 1024) * 256 + (px % 36_000) // 1024 + (px // 36_000) * 65_536
        code = np.empty(px.shape, dtype=np.uint8)
        for k in np.unique(key):
            here = key == k
            t = tiffs[k >> 16].tile(((k & 0xFFFF) >> 8) * 36 + (k & 0xFF))
            code[here] = 10 if t is None else lut[t[py[here] % 1024, (px[here] % 36_000) % 1024]]
        code[code == 0] = 10  # not mapped: open sea
        cells = code.reshape(64, fine, AN, fine).transpose(0, 2, 1, 3).reshape(64, AN, -1)
        both[1, y : y + 64] = np.round((cells == 10).mean(axis=2) * 255)
        counts = np.stack([(cells == c).sum(axis=2) for c in range(1, 10)])
        best = np.array((0, *codes), dtype=np.uint8)[counts.argmax(axis=0) + 1]
        both[0, y : y + 64] = np.where(counts.max(axis=0) > 0, best, 0)

    parallel([lambda y=y: band(y) for y in range(0, AN, 64)])
    np.save(done, both)
    return both[0], both[1]


def gather() -> dict[str, np.ndarray]:
    """Every source on the map's grids."""
    t0 = time.time()
    src = {
        "core_h": heights(CORE_M, HN, 2, "core"),
        # Twice as fine as needed, so that the outer map can average.
        "outer_h": heights(OUTER_M, 2 * HN - 1, 4, "outer"),
    }
    print(f"      Heights {time.time() - t0:.0f} s")
    src["core_c"], src["core_w"] = land_cover(CORE_M, "core", 2)
    src["outer_c"], src["outer_w"] = land_cover(OUTER_M, "outer", 4)
    print(f"      Land cover {time.time() - t0:.0f} s")
    src["core_rgb"], src["outer_rgb"] = parallel([
        lambda: satellite(CORE_M, "core"), lambda: satellite(OUTER_M, "outer")
    ])  # fmt: skip
    print(f"      Colour {time.time() - t0:.0f} s")
    return src


# -------------------------------------------------------------- water and land


def resample(a: np.ndarray, size: int, kind=Image.Resampling.BILINEAR) -> np.ndarray:
    return np.array(Image.fromarray(a.astype(np.float32)).resize((size, size), kind))


def blur(a: np.ndarray, factor: int) -> np.ndarray:
    """A wide soft average, about `factor` pixels across."""
    n = a.shape[0]
    return resample(resample(a, n // factor, Image.Resampling.BOX), n, Image.Resampling.BICUBIC)


def noise(size: int, cells: tuple[int, ...], seed: int) -> np.ndarray:
    """Smooth noise of several scales, about -1..1."""
    rng = np.random.default_rng(seed)
    out = np.zeros((size, size), dtype=np.float32)
    for k, c in enumerate(cells):
        out += resample(rng.uniform(-1, 1, (c, c)), size, Image.Resampling.BICUBIC) * 0.55**k
    return out / sum(0.55**k for k in range(len(cells)))


def on_texels(points: np.ndarray) -> np.ndarray:
    """Heights at the centres of the AN x AN texels, bilinear."""
    n = points.shape[0]
    p = (np.arange(AN) + 0.5) / AN * (n - 1)
    i = np.minimum(p.astype(int), n - 2)
    f = (p - i).astype(np.float32)
    rows = points[i] * (1 - f[:, None]) + points[i + 1] * f[:, None]
    return rows[:, i] * (1 - f) + rows[:, i + 1] * f


def label_level(mask: np.ndarray, h: np.ndarray, step_m: float) -> tuple[np.ndarray, int]:
    """Numbers the connected parts of `mask` in which neighbours differ by
    less than `step_m`, from 1. So a lake is one part and the river that
    leaves it another."""
    n = mask.shape[1]
    joined = mask[:, 1:] & mask[:, :-1] & (np.abs(np.diff(h, axis=1)) < step_m)
    first = mask.copy()
    first[:, 1:] &= ~joined
    run = np.where(mask, np.cumsum(first.ravel()).reshape(mask.shape), 0)
    down = mask[1:] & mask[:-1] & (np.abs(np.diff(h, axis=0)) < step_m)
    pairs = np.unique(run[1:][down].astype(np.int64) << 32 | run[:-1][down])
    a, b = pairs >> 32, pairs & 0xFFFFFFFF
    root = np.arange(int(run.max()) + 1)
    while True:
        ra, rb = root[a], root[b]
        if np.array_equal(ra, rb):
            break
        low = np.minimum(ra, rb)
        np.minimum.at(root, ra, low)
        np.minimum.at(root, rb, low)
        while not np.array_equal(root, root[root]):
            root = root[root]
    _, dense = np.unique(root, return_inverse=True)
    assert n == mask.shape[1]
    return dense[run].astype(np.int32), int(dense.max())


class Ground:
    """What is sea, lake and land at one level of the map, on texels."""

    def __init__(self, h: np.ndarray, cover: np.ndarray, share: np.ndarray, min_lake: int):
        water = share >= 128
        self.no_data = np.isnan(h)
        h = np.where(self.no_data, 0.0, h).astype(np.float32)
        t = on_texels(h)
        # Kartverket's sea is 0 m or missing. Land that it does not know is a
        # ship, a cloud or a tidal flat, except in its hole in Sweden.
        missing = on_texels(self.no_data.astype(np.float32)) > 0.5
        water |= (t < 0.15) & ~(missing & ~water)
        self.part, count = label_level(water, t, 0.25)
        area = np.bincount(self.part.ravel(), minlength=count + 1)
        mean = np.bincount(self.part.ravel(), t.ravel(), count + 1) / np.maximum(area, 1)
        is_sea = (mean < 0.8) & (area > 0)
        is_lake = ~is_sea & (area >= min_lake)
        is_sea[0] = is_lake[0] = False
        self.level = mean.astype(np.float32)
        self.is_lake = is_lake
        self.sea = is_sea[self.part]
        # Specks of water that the heights put above the sea are skerries.
        self.cover = np.where(water & ~self.sea & ~is_lake[self.part], BARE, cover)
        self.h = h
        self.dropped = np.zeros_like(water)

    def lake(self) -> np.ndarray:
        return self.is_lake[self.part]

    def drop_lakes(self, gone: np.ndarray, repaint: bool = True) -> None:
        """Turns the marked parts into land, and marks them to be repainted."""
        lost = gone[self.part] & self.lake()
        self.cover[lost] = MOSS
        self.dropped |= lost & repaint
        self.is_lake &= ~gone


def around_points(texels: np.ndarray, n: int) -> np.ndarray:
    """How many of the four texel blocks that touch each of `n` x `n` height
    points are set, where a block is one texel."""
    k = AN // (n - 1)
    t = np.pad(texels.astype(np.uint8), 1, mode="edge")
    a, b = np.arange(n) * k, np.arange(n) * k + 1
    return t[np.ix_(a, a)] + t[np.ix_(a, b)] + t[np.ix_(b, a)] + t[np.ix_(b, b)]


def lake_points(g: Ground, n: int) -> tuple[np.ndarray, np.ndarray]:
    """Height points that lie in a lake with all their texels, and its level."""
    k = AN // (n - 1)
    p = np.pad(np.where(g.lake(), g.part, 0), 1, mode="edge")
    a, b = np.arange(n) * k, np.arange(n) * k + 1
    c = [p[np.ix_(i, j)] for i in (a, b) for j in (a, b)]
    inside = (c[0] > 0) & (c[0] == c[1]) & (c[0] == c[2]) & (c[0] == c[3])
    return inside, g.level[np.where(inside, c[0], 0)]


def fill_sweden(h: np.ndarray, no_data: np.ndarray, dry: np.ndarray) -> np.ndarray:
    """Carries the last known height eastwards into the hole of the source."""
    hole = no_data & dry
    known = np.where(~no_data, np.arange(h.shape[1]), 0)
    last = np.maximum.accumulate(known, axis=1)
    return np.where(hole, np.take_along_axis(h, last, axis=1), h)


# --------------------------------------------------------------------- airbase


def runway_space(x, z):
    """`(across, along)` of world metres."""
    cx, cz, _, heading, _, _ = RUNWAY
    c, s = math.cos(math.radians(heading)), math.sin(math.radians(heading))
    return (x - cx) * c + (z - cz) * s, (x - cx) * s - (z - cz) * c


def beside_base(across, along):
    """Metres from the ground that the base needs flat. The buildings reach
    446 m to the right of the runway and 512 m along it, D-292."""
    def outside(a0, a1, half):
        da = np.maximum(np.maximum(a0 - across, across - a1), 0.0)
        return np.hypot(da, np.maximum(np.abs(along) - half, 0.0))

    return np.minimum(outside(-90.0, 262.0, 0.5 * RUNWAY[4] + 90.0), outside(200.0, 460.0, 540.0))


def grid_xz(extent_m: float, n: int, centres: bool):
    """World x and z of `n` x `n` texel centres or height points."""
    c = (np.arange(n) + (0.5 if centres else 0.0)) * extent_m / (n if centres else n - 1)
    c = (c - extent_m / 2).astype(np.float32)
    return np.meshgrid(c, c)


# --------------------------------------------------------------------- heights


def core_heights(g: Ground) -> np.ndarray:
    sea = around_points(g.sea, HN)
    h = np.where((sea == 4) | ((sea >= 2) & (g.h < 1.0)), 0.0, np.maximum(g.h, SHORE_M))
    inside, level = lake_points(g, HN)
    h = np.where(inside, level, h)
    x, z = grid_xz(CORE_M, HN, False)
    near = 1.0 - ft.smoothstep(0.0, 260.0, beside_base(*runway_space(x, z)))
    return np.where(h > 0.0, h * (1 - near) + RUNWAY[2] * near, 0.0).astype(np.float32)


def outer_heights(g: Ground) -> np.ndarray:
    sea = around_points(g.sea, HN)
    # Average the finer source about each point.
    p = np.pad(g.h, 1, mode="edge")
    p = p[:-2] * 0.25 + p[1:-1] * 0.5 + p[2:] * 0.25
    h = (p[:, :-2] * 0.25 + p[:, 1:-1] * 0.5 + p[:, 2:] * 0.25)[::2, ::2]
    # Averages shave ridges: those keep their own height, and a summit the
    # highest one beside it.
    q = np.pad(g.h, 1)
    top = np.max([q[1 + j : 2 * HN + j : 2, 1 + i : 2 * HN + i : 2]
                  for j in (-1, 0, 1) for i in (-1, 0, 1)], axis=0)  # fmt: skip
    h = np.maximum(h, g.h[::2, ::2])
    wide = np.pad(h, 1)
    around = np.max([wide[1 + j : HN + 1 + j, 1 + i : HN + 1 + i]
                     for j in (-1, 0, 1) for i in (-1, 0, 1)], axis=0)  # fmt: skip
    h = np.where((h >= around) & (h > 100.0), top, h)
    land = sea <= 2
    padded = np.pad(land, 1)
    beside = sum(
        padded[1 + j : HN + 1 + j, 1 + i : HN + 1 + i] for j in (-1, 0, 1) for i in (-1, 0, 1)
    )
    # A small island has no point of its own: give it the nearest one.
    islet = (sea == 3) & (beside == 0)
    h = np.where(land, np.maximum(h, SHORE_M), np.where(islet, np.maximum(top, 2.0), 0.0))
    inside, level = lake_points(g, HN)
    return np.where(inside, level, h).astype(np.float32)


def inland(h: np.ndarray) -> np.ndarray:
    """Metres from the invented shore along the edge of the outer map, at its
    height points. Valleys drown first, so the shore gets fjords and heads."""
    x, z = grid_xz(OUTER_M, HN, False)
    edge = OUTER_M / 2 - np.maximum(np.abs(x), np.abs(z))
    relief = np.clip((blur(h[:-1, :-1], 16) - 550.0) * 7.0, -4_000.0, 3_000.0)
    relief = np.pad(relief, (0, 1), mode="edge")
    shore = edge - 5_000.0 + relief - 3_500.0 * noise(HN, (14, 31, 67, 140), 7)
    # Never on the edge itself: beyond it there is only sea.
    return np.minimum(shore, 2.0 * edge - 3_000.0 - 2_800.0 * noise(HN, (23, 47, 110), 8))


def join(core: np.ndarray, outer: np.ndarray, core_sea: np.ndarray):
    """Quantises both maps to one range and makes them agree at the border.
    Sample 0 is 0 m, so the sea is exact."""
    o0, o1 = ft.CORE_OFFSET_CELLS, ft.CORE_OFFSET_CELLS + ft.CORE_CELLS_IN_OUTER + 1
    outer = outer.copy()
    outer[o0:o1, o0:o1] = core[::4, ::4]
    coarse = ft.eval_outer_triangulated_on_core(outer)
    i = np.arange(HN)
    cells = np.minimum(np.minimum(i, HN - 1 - i)[None, :], np.minimum(i, HN - 1 - i)[:, None])
    w = ft.smoothstep(0.0, ft.CORE_HEIGHT_BLEND_M / 20.0, cells.astype(np.float32))
    core = np.where(core_sea & (cells > 0), 0.0, coarse * (1 - w) + core * w)
    core[~core_sea & (cells > 0)] = np.maximum(core[~core_sea & (cells > 0)], SHORE_M)
    max_m = math.ceil((max(core.max(), outer.max()) + 20.0) / 10.0) * 10.0
    q_core = np.round(core / max_m * 65535.0).astype(np.uint16)
    q_outer = np.round(outer / max_m * 65535.0).astype(np.uint16)
    q_outer[o0:o1, o0:o1] = q_core[::4, ::4]
    ft.enforce_core_border_halving(q_core)
    ft.assert_height_invariants(q_core, q_outer, 0.0, max_m)
    return q_core, q_outer, max_m


# --------------------------------------------------------------------- colours

# The open sea, linear light. The game paints the same beyond the map.
DEEP_SRGB = (26, 48, 62)
DEEP = (np.array(DEEP_SRGB, dtype=np.float32) / 255.0) ** 2.2
# The 2016 mosaic is dark and has a blue veil. These two numbers per channel
# (linear light, times and plus) bring the median of its woods and of its bare
# rock to the tones of the same classes in Sierra, the woods a little greener.
GRADE = np.array([[2.13, 1.95, 2.06], [0.0113, 0.0050, -0.0246]], dtype=np.float32)
# Low open ground, linear light.
HEATH = np.array([0.066, 0.098, 0.048], dtype=np.float32)
# Grass round the runway.
MOWN = np.array([0.052, 0.098, 0.052], dtype=np.float32)
LUMA = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)


# Tables instead of powers: 50 million of those take half a minute.
TO_LINEAR = ((np.arange(256) / 255.0) ** 2.2).astype(np.float32)
TO_SRGB = np.round((np.arange(8193) / 8192.0) ** (1 / 2.2) * 255).astype(np.uint8)


def srgb(lin: np.ndarray) -> np.ndarray:
    return TO_SRGB[(np.clip(lin, 0.0, 1.0) * 8192.0 + 0.5).astype(np.int32)]


def paint(rgb, g: Ground, h: np.ndarray, extent_m: float, ease: np.ndarray | None):
    """Colour with material in alpha, and land use. `h` are final heights and
    `ease` is how much is left of the real ones, 0 at the invented shore."""
    texel = extent_m / AN
    t = on_texels(h)
    gz, gx = np.gradient(h, extent_m / (HN - 1))
    ny = on_texels((1.0 / np.sqrt(gx * gx + gz * gz + 1.0)).astype(np.float32))
    # The water of a 10 m picture must not climb the cliffs of a 20 m mesh, and
    # rocks awash that no height point caught lie at the level of the sea.
    awash = ~g.sea & (t < 0.02)
    sea = (g.sea & (t < 4.0)) | awash
    lake = g.lake()
    water = sea | lake
    cover = np.where(g.sea & ~sea, BARE, g.cover)

    lin = TO_LINEAR[rgb]
    luma = lin @ LUMA
    pale = lin.min(axis=2) / np.maximum(lin.max(axis=2), 1e-4)
    snow = ~water & (luma > np.where(cover == ICE, 0.14, 0.30)) & (pale > 0.55) & (t > 350.0)
    tree = ~water & ~snow & (cover == TREE)
    steep = 1.0 - ny
    low = (t < 160.0) & (steep < 0.03)
    grass = ~water & ~snow & np.isin(cover, (GRASS, CROP))
    rock = ~water & ~snow & (
        (cover == BARE) | (cover == ICE) | (~tree & (cover != BUILT) & ((steep > 0.09) | (t > 950.0)))
    )  # fmt: skip

    out = lin * GRADE[0] + GRADE[1]
    # Leaves are never blue-green: the veil is thickest over dark woods.
    green = out[..., 1]
    out[..., 0] = np.maximum(out[..., 0], 0.62 * green)
    out[..., 2] = np.clip(out[..., 2], 0.42 * green, np.maximum(0.58 * green, out[..., 0]))
    # Lakes that had to go, the real runway and the invented lowland get heath.
    heath = np.clip(blur(g.dropped.astype(np.float32), 4) * 3.0, 0.0, 1.0)
    if ease is not None:
        # Real colour stays where it suits low ground; snow and scree do not.
        odd = ft.smoothstep(0.10, 0.22, luma)
        heath = np.maximum(heath, (1.0 - ft.smoothstep(0.1, 0.75, ease)) * odd)
        # Snow ends in a ragged line, not in a fog.
        line = ease + 0.20 * noise(AN, (150, 420, 1100), 9)
        heath = np.where((luma > 0.14) & (pale > 0.55), 1.0 - ft.smoothstep(0.42, 0.46, line), heath)
    x, z = grid_xz(extent_m, AN, True)
    (ax, az), (bx, bz) = OLD_RUNWAY
    along = np.clip(((x - ax) * (bx - ax) + (z - az) * (bz - az))
                    / ((bx - ax) ** 2 + (bz - az) ** 2), 0, 1)  # fmt: skip
    off = np.hypot(x - ax - along * (bx - ax), z - az - along * (bz - az))
    grass_strip = 0.9 * (1.0 - ft.smoothstep(150.0, 260.0, off))
    near = beside_base(*runway_space(x, z))
    grass_strip = np.maximum(grass_strip, 0.9 * (1.0 - ft.smoothstep(20.0, 120.0, near)))
    mottle = 0.80 + 0.40 * np.clip(luma / np.maximum(blur(luma, 8), 1e-3), 0.0, 2.0) * 0.5
    # Bog, heath and gravel take turns where a large lake was.
    mottle = mottle * (1.0 + 0.35 * noise(AN, (260, 900), 3))
    for tone, much in ((HEATH, heath), (MOWN, grass_strip.astype(np.float32))):
        out += (tone * mottle[..., None] - out) * much[..., None]
    snow &= heath < 0.5
    # Roll off instead of clipping, and let snow be white.
    high = out > 0.45
    out[high] = 0.45 + 0.40 * np.tanh((out[high] - 0.45) / 0.40)
    out[snow] = out[snow] * 0.35 + np.array([0.80, 0.83, 0.87], dtype=np.float32) * 0.65

    # Sea: one deep blue, so that the seam of the mosaic is gone, and real pale
    # shallows where the satellite saw the bottom near a shore.
    ratio = blur(lin[..., 1], 2) / np.maximum(blur(lin[..., 2], 2), 1e-4)
    bright = blur(lin[..., 1], 2)
    dry = blur((~sea).astype(np.float32), max(2, int(1_280 / texel)))
    bottom = (
        ft.smoothstep(0.55, 0.95, ratio)
        * ft.smoothstep(0.010, 0.05, bright)
        * ft.smoothstep(0.01, 0.10, dry)
    )
    shore = blur((~sea).astype(np.float32), max(2, int(160 / texel)))
    bottom[awash] = 1.0
    bottom = np.maximum(bottom, 0.35 * np.clip(shore, 0.0, 1.0))[..., None]
    if ease is not None:
        bottom[ease <= 0.0] = 0.0
    pale_sea = np.clip(lin * 1.9, DEEP, 0.40)
    shallow = pale_sea * 0.75 + np.array([0.030, 0.115, 0.125], dtype=np.float32) * 0.25
    out = np.where(sea[..., None], DEEP * (1 - bottom) + shallow * bottom, out)
    # Lakes keep the colour they have, glacier lakes turquoise.
    tarn = lin * 1.2 + ((lin * 1.2) @ LUMA)[..., None] * 0.6
    out = np.where(lake[..., None], DEEP * 0.5 + tarn * 0.5, out)

    dark = luma < np.percentile(luma[tree], 25) if tree.any() else tree
    lu = np.full((AN, AN), SCRUB, dtype=np.uint8)
    lu[grass & low] = np.where(luma > 0.055, PASTURE, MEADOW)[grass & low]
    lu[~water & ~snow & (cover == CROP) & low] = BARLEY
    lu[~water & (cover == BUILT)] = VILLAGE
    lu[tree] = np.where(dark & (t < 350.0), CONIFER, DECIDUOUS)[tree]
    lu[rock | snow] = ROCK
    lu[water] = LU_WATER

    alpha = np.full((AN, AN), 128, dtype=np.uint8)
    alpha[rock] = 64
    alpha[snow] = 200
    alpha[tree] = 255
    alpha[water] = 0
    base = (near < 60.0) & ~water
    lu[base] = PASTURE
    alpha[base & (alpha == 255)] = 128
    rgba = np.empty((AN, AN, 4), dtype=np.uint8)
    rgba[..., :3] = srgb(out)
    rgba[..., 3] = alpha
    return rgba, lu


# ---------------------------------------------------------------------- output


def blend_core_colour(core: np.ndarray, outer: np.ndarray) -> None:
    """Eases the last kilometre of the core's colour into the outer map. Not
    the function for Sierra: Pillow weighs colour with alpha when it resizes
    RGBA, and alpha is 0 on water, which would turn black."""
    a, b = AN * 3 // 8, AN * 5 // 8
    c = np.minimum(np.arange(AN) + 0.5, AN - np.arange(AN) - 0.5) * CORE_M / AN
    w = ft.smoothstep(0.0, ft.CORE_TEX_BLEND_M, np.minimum(c[None, :], c[:, None]))
    for k in range(4):
        table = TO_LINEAR if k < 3 else np.arange(256, dtype=np.float32)
        mix = resample(table[outer[a:b, a:b, k]], AN) * (1 - w) + table[core[..., k]] * w
        core[..., k] = srgb(mix) if k < 3 else np.round(mix)


def write_ron(path: pathlib.Path, max_m: float, sea_fields: bool) -> None:
    x, z, elev, heading, length, width = RUNWAY
    sx, salt, sz, shdg, speed = START
    sky = "    sea_level_m: Some(0.0),\n    sky: Nordic,\n" if sea_fields else ""
    plain = ", ".join(str(c) for c in DEEP_SRGB)
    path.write_text(f"""TerrainDesc(
    name: "Nordland",
    provenance: "Norwegian coast around Bodø, EPSG:25833, core 449520..490480 E, 7452520..7493480 N, outer 388080..551920 E, 7391080..7554920 N. Heights: NHM DTM, ©Kartverket, CC BY 4.0. Colour: EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016), CC BY 4.0. Land cover: © ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium, CC BY 4.0. All changed: levelled, recoloured and, along the land edges of the map, given an invented shore. Baked by scripts/fetch_nordland.py.",
    heightfield: HeightfieldDesc(
        file: "height.png",
        spacing_m: 20.0,
        min_m: 0.0,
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
            min_m: 0.0,
            max_m: {max_m:.1f},
        ),
        land_use_file: "outer_landuse.png",
        albedo_file: Some("outer_albedo.png"),
        surface_file: Some("outer_normal_ao.png"),
    )),
    base_level_m: 0.0,
{sky}    edge_blend_m: {EDGE_M:.1f},
    free_flight: FreeFlightStart(
        x_m: {sx:.1f},
        altitude_m: {salt:.1f},
        z_m: {sz:.1f},
        heading_deg: {shdg:.1f},
        speed_mps: {speed:.1f},
    ),
    location: (latitude_deg: 67.36, longitude_deg: 14.3, utc_offset_h: 1.0),
    airfields: [
        AirfieldDesc(
            name: "Nordland Air Base (RWY 07/25)",
            center_x_m: {x:.1f},
            center_z_m: {z:.1f},
            elevation_m: {elev:.1f},
            heading_deg: {heading:.1f},
            length_m: {length:.1f},
            width_m: {width:.1f},
        ),
    ],
    palette: LandPalette(
        classes: {{
            Pasture: ClassStyle(albedo: (104, 122, 72), variation: 0.08, mottle: 0.1),
            Meadow: ClassStyle(albedo: (90, 112, 64), variation: 0.08, mottle: 0.1),
            Wheat: ClassStyle(albedo: (150, 142, 100), variation: 0.08, mottle: 0.08),
            Barley: ClassStyle(albedo: (138, 142, 92), variation: 0.08, mottle: 0.08),
            Ploughed: ClassStyle(albedo: (104, 88, 72), variation: 0.1, mottle: 0.1),
            Fallow: ClassStyle(albedo: (126, 122, 90), variation: 0.08, mottle: 0.1),
            RootCrop: ClassStyle(albedo: (80, 100, 60), variation: 0.08, mottle: 0.1),
            Hedgerow: ClassStyle(albedo: (56, 72, 46), variation: 0.06, mottle: 0.15),
            Deciduous: ClassStyle(albedo: (66, 86, 48), variation: 0.08, mottle: 0.2),
            Conifer: ClassStyle(albedo: (42, 60, 42), variation: 0.06, mottle: 0.2),
            Scrub: ClassStyle(albedo: (102, 104, 74), variation: 0.1, mottle: 0.16),
            Rock: ClassStyle(albedo: (124, 122, 116), variation: 0.08, mottle: 0.18),
            Orchard: ClassStyle(albedo: (78, 96, 58), variation: 0.06, mottle: 0.18),
            Village: ClassStyle(albedo: (128, 122, 114), variation: 0.12, mottle: 0.18),
            Road: ClassStyle(albedo: (98, 96, 92), variation: 0.04, mottle: 0.06),
            Water: ClassStyle(albedo: ({plain}), variation: 0.02, mottle: 0.02),
        }},
        distant_plain: ({plain}),
    ),
)
""", encoding="utf-8")


def save_heights(path: pathlib.Path, q: np.ndarray) -> None:
    Image.frombytes("I;16", (HN, HN), q.tobytes()).save(path, compress_level=6)


def bake(out: pathlib.Path, preview: pathlib.Path | None, sea_fields: bool) -> None:
    t0 = time.time()

    def say(text: str) -> None:
        print(f"[{time.time() - t0:5.0f} s] {text}", flush=True)

    out.mkdir(parents=True, exist_ok=True)
    say("Sources")
    src = gather()

    say("Sea, lakes and land")
    core_g, outer_g = parallel([
        lambda: Ground(src["core_h"], src["core_c"], src["core_w"], 12),
        lambda: Ground(src["outer_h"], src["outer_c"], src["outer_w"], 6),
    ])  # fmt: skip
    outer_g.h = fill_sweden(outer_g.h, outer_g.no_data, around_points_fine(~outer_g.sea))
    # The invented shore, and lakes on ground that now slopes.
    shore_pts = inland(outer_g.h[::2, ::2])
    from_shore = on_texels(shore_pts.astype(np.float32))
    ease = ft.smoothstep(0.0, EDGE_M - 2_000.0, from_shore).astype(np.float32)
    n = outer_g.level.size
    lo, hi = np.full(n, 1.0, np.float32), np.zeros(n, np.float32)
    np.minimum.at(lo, outer_g.part.ravel(), ease.ravel())
    np.maximum.at(hi, outer_g.part.ravel(), ease.ravel())
    outer_g.drop_lakes(((hi - lo) * outer_g.level > 1.0) | (lo <= 0.0))
    outer_g.level *= np.where(outer_g.is_lake, lo, 1.0)

    # WorldCover takes dark asphalt, roofs and the white apron at Bodø for water.
    # There is no lake on that headland.
    for g, extent in ((core_g, CORE_M), (outer_g, OUTER_M)):
        x, z = grid_xz(extent, AN, True)
        town = (x > -300.0) & (x < 6_200.0) & (z > 8_200.0) & (z < 13_000.0) & g.lake()
        gone = np.zeros(g.level.size, dtype=bool)
        gone[np.unique(g.part[town])] = True
        gone[0] = False
        g.drop_lakes(gone, repaint=False)

    say("Heights")
    core_h = core_heights(core_g)
    outer_h = outer_heights(outer_g)
    in_lake, _ = lake_points(outer_g, HN)
    eased = np.maximum(outer_h * ft.smoothstep(0.0, EDGE_M - 2_000.0, shore_pts), SHORE_M)
    outer_h = np.where((outer_h > 0.0) & ~in_lake, eased, outer_h)
    outer_h[shore_pts <= 0.0] = 0.0
    outer_g.sea |= from_shore <= 0.0
    q_core, q_outer, max_m = join(core_h, outer_h, core_h == 0.0)
    core_f = q_core.astype(np.float32) * (max_m / 65535.0)
    outer_f = q_outer.astype(np.float32) * (max_m / 65535.0)
    save_heights(out / "height.png", q_core)
    save_heights(out / "outer_height.png", q_outer)

    say("Slopes and sky light")
    surf = parallel([
        lambda: ft.compute_normals_and_ao(core_f, 20.0, [1, 2, 3, 5, 7, 10, 14, 20, 28, 38, 52, 70, 96]),
        lambda: ft.compute_normals_and_ao(outer_f, 80.0, [1, 2, 3, 4, 6, 9, 13, 19, 28]),
    ])  # fmt: skip

    say("Colours")
    (outer_a, outer_lu), (core_a, core_lu) = parallel([
        lambda: paint(src["outer_rgb"], outer_g, outer_f, OUTER_M, ease),
        lambda: paint(src["core_rgb"], core_g, core_f, CORE_M, None),
    ])  # fmt: skip
    # Only for the slopes: a tiny picture stands in for the colours.
    ft.blend_core_maps_to_outer(np.zeros((8, 8, 4), np.uint8), outer_a, surf[0], surf[1], ft.CORE_TEX_BLEND_M)
    blend_core_colour(core_a, outer_a)
    # The renderer finds the shore from land use: water there is alpha 0 here.
    for a, lu in ((core_a, core_lu), (outer_a, outer_lu)):
        a[..., 3] = np.where(lu == LU_WATER, 0, np.maximum(a[..., 3], 64))
    x, z, _, heading, length, width = RUNWAY
    for a, extent in ((core_a, CORE_M), (outer_a, OUTER_M)):
        ft.paint_airbase_on_albedo(a[..., :3], a[..., 3], extent, x, z, heading, length, width)

    say("Files")
    images = {
        "normal_ao.png": surf[0], "outer_normal_ao.png": surf[1],
        "albedo.png": core_a, "outer_albedo.png": outer_a,
        "landuse.png": core_lu, "outer_landuse.png": outer_lu,
    }  # fmt: skip
    parallel([
        lambda name=name, a=a: Image.fromarray(a).save(out / name, compress_level=6)
        for name, a in images.items()
    ])  # fmt: skip
    (out / "detail.png").write_bytes(pathlib.Path("data/terrain/sierra/detail.png").read_bytes())
    write_ron(out / "terrain.ron", max_m, sea_fields)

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
            Image.fromarray(colours[lu[::3, ::3]]).save(preview / f"{name}_landuse.png")
    size = sum(f.stat().st_size for f in out.iterdir()) / 1e6
    say(f"Done: {out}, {size:.1f} MB, heights 0..{max_m:.0f} m")


def around_points_fine(texels: np.ndarray) -> np.ndarray:
    """True at each of the (AN + 1)² texel corners with a set texel beside it."""
    t = np.pad(texels, 1, mode="edge")
    return t[1:, 1:] | t[:-1, 1:] | t[1:, :-1] | t[:-1, :-1]


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--out", type=pathlib.Path, default=pathlib.Path("data/terrain/nordland"))
    p.add_argument("--preview", type=pathlib.Path, help="directory for pictures to look at")
    p.add_argument("--no-sea-fields", action="store_true", help="leave out sky and sea_level_m")
    p.add_argument("--self-test", action="store_true", help="only check the projection")
    args = p.parse_args()
    self_test()
    if not args.self_test:
        bake(args.out, args.preview, not args.no_sea_fields)
    return 0


if __name__ == "__main__":
    sys.exit(main())
