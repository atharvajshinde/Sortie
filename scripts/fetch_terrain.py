#!/usr/bin/env python3
"""Offline real-world terrain fetcher and baker for Sortie (Decisions D-084, D-230).

Downloads 100% Public Domain U.S. Geological Survey data in exact UTM 11N metres
(no login, no CAPTCHA), caching raw tiles under `.cache/terrain/`:
  - Elevation: USGS 3DEP Elevation ImageServer (32-bit float GeoTIFF)
  - Satellite RGB: USGS The National Map USGSImageryOnly (NAIP / High-Res Ortho)

Default theatre: "Sierra Range" (163.84 x 163.84 km outer + 40.96 x 40.96 km
high-resolution core centred on world (0, 0), UTM 11N EPSG:26911):
  - Core : 376000..416960 E, 4044000..4084960 N (20 m heights, 10 m albedo)
  - Outer: 314560..478400 E, 3982560..4146400 N (80 m heights, 40 m albedo)

Outputs into --out (default data/terrain/sierra/):
  - height.png          : 2049x2049 16-bit greyscale PNG (20 m core)
  - albedo.png          : 4096x4096 8-bit RGBA PNG (10 m core)
  - normal_ao.png       : 2049x2049 8-bit RGBA PNG (core normals + horizon AO)
  - landuse.png         : 4096x4096 8-bit greyscale PNG (core land-cover classes)
  - outer_height.png    : 2049x2049 16-bit greyscale PNG (80 m outer, shared min/max)
  - outer_albedo.png    : 4096x4096 8-bit RGBA PNG (40 m outer)
  - outer_normal_ao.png : 2049x2049 8-bit RGBA PNG (outer normals + horizon AO)
  - outer_landuse.png   : 4096x4096 8-bit greyscale PNG (outer land-cover classes)
  - detail.png          : 512x512 8-bit RGBA PNG (4 Poly Haven CC0 detail channels)
  - terrain.ron         : Sortie TerrainDesc metadata including outer & airfield
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import io
import math
import pathlib
import sys
import time

import numpy as np
import requests
from PIL import Image

DEM_ENDPOINT = (
    "https://elevation.nationalmap.gov/arcgis/rest/services/"
    "3DEPElevation/ImageServer/exportImage"
)
IMAGERY_ENDPOINT = (
    "https://basemap.nationalmap.gov/arcgis/rest/services/"
    "USGSImageryOnly/MapServer/export"
)
POLYHAVEN_FILES_API = "https://api.polyhaven.com/files/{asset}"
DETAIL_ASSETS = {
    "rock": "aerial_rocks_02",
    "grass": "aerial_grass_rock",
    "sand": "sand_01",
    "snow": "snow_02",
}
DETAIL_SIZE = 512

# Default region: Owens Valley & Sierra Nevada (UTM Zone 11N, EPSG:26911).
DEFAULT_SR = "26911"
CORE_XMIN = 376_000.0
CORE_YMIN = 4_044_000.0
CORE_EXTENT_M = 40_960.0

OUTER_XMIN = 314_560.0
OUTER_YMIN = 3_982_560.0
OUTER_EXTENT_M = 163_840.0

# Core occupies outer cells [768..=1280] (512 outer cells = 40,960 m).
CORE_OFFSET_CELLS = 768
CORE_CELLS_IN_OUTER = 512

HEIGHT_SIZE = 2049
ALBEDO_SIZE = 4096

# Outer edge of the full 163.84 km map blends to base_level_m and distant_plain.
OUTER_EDGE_BLEND_M = 12_000.0
# Core edge eases into outer triangulated surface over last 640 m (8 outer cells).
CORE_HEIGHT_BLEND_M = 640.0
# Core colour, material and normals blend to outer over last 1,000 m.
CORE_TEX_BLEND_M = 1_000.0
# Classification reference elevation for Owens Valley floor (decoupled from base_level_m).
CLASSIFY_BASE_M = 1_160.0

# Fixed Sierra Range AFB RWY 16/34 pose (missions and spawn points depend on it).
AIRBASE_X_M = 9_840.0
AIRBASE_Z_M = 7_680.0
AIRBASE_ELEV_M = 1_123.4
AIRBASE_HDG_DEG = 340.0
AIRBASE_LEN_M = 3_000.0
AIRBASE_WID_M = 45.0

CACHE_DIR = pathlib.Path(".cache/terrain")


def cached_fetch(
    url: str,
    params: dict[str, str],
    label: str,
    cache_key: str,
    cache_dir: pathlib.Path = CACHE_DIR,
) -> bytes:
    cache_dir.mkdir(parents=True, exist_ok=True)
    path = cache_dir / cache_key
    if path.is_file() and path.stat().st_size > 512:
        return path.read_bytes()
    last_err: Exception | None = None
    for attempt in range(6):
        try:
            r = requests.get(url, params=params, timeout=120)
            if r.status_code == 200 and len(r.content) > 512:
                tmp = path.with_suffix(path.suffix + ".tmp")
                tmp.write_bytes(r.content)
                tmp.replace(path)
                return r.content
            last_err = RuntimeError(f"{label}: HTTP {r.status_code} ({len(r.content)} B)")
        except Exception as exc:
            last_err = exc
        time.sleep(2.5 * (attempt + 1))
    raise RuntimeError(f"Failed to fetch {label}: {last_err}")


def fetch_dem_grid(
    xmin: float,
    ymin: float,
    extent_m: float,
    size: int,
    sr: str,
    tag: str,
    tiles: int = 4,
    cache_dir: pathlib.Path = CACHE_DIR,
) -> np.ndarray:
    """Fetches a `size x size` float32 elevation grid (row 0 = north) via tiled 3DEP requests."""
    edges = np.linspace(0, size, tiles + 1, dtype=int)
    step = extent_m / (size - 1)
    out = np.zeros((size, size), dtype=np.float32)

    def fetch_tile(tx: int, ty: int) -> tuple[int, int, int, int, np.ndarray]:
        ix0, ix1 = int(edges[tx]), int(edges[tx + 1])
        iy0, iy1 = int(edges[ty]), int(edges[ty + 1])
        tw, th = ix1 - ix0, iy1 - iy0
        tx0 = xmin + (ix0 - 0.5) * step
        tx1 = xmin + (ix1 - 0.5) * step
        ty_north = (ymin + extent_m) - (iy0 - 0.5) * step
        ty_south = (ymin + extent_m) - (iy1 - 0.5) * step
        params = {
            "bbox": f"{tx0:.3f},{ty_south:.3f},{tx1:.3f},{ty_north:.3f}",
            "bboxSR": sr,
            "imageSR": sr,
            "size": f"{tw},{th}",
            "format": "tiff",
            "pixelType": "F32",
            "interpolation": "RSP_BilinearInterpolation",
            "f": "image",
        }
        sig = hashlib.sha256(f"{params['bbox']}|{tw}x{th}|{sr}".encode()).hexdigest()[:12]
        key = f"dem_{tag}_t{tx}_{ty}_{sig}.tif"
        raw = cached_fetch(DEM_ENDPOINT, params, f"3DEP {tag} ({tx},{ty})", key, cache_dir)
        arr = np.array(Image.open(io.BytesIO(raw)), dtype=np.float32)
        if arr.shape != (th, tw):
            arr = np.array(
                Image.fromarray(arr).resize((tw, th), Image.Resampling.BILINEAR),
                dtype=np.float32,
            )
        return ix0, ix1, iy0, iy1, arr

    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        futs = [pool.submit(fetch_tile, tx, ty) for ty in range(tiles) for tx in range(tiles)]
        for fut in concurrent.futures.as_completed(futs):
            ix0, ix1, iy0, iy1, arr = fut.result()
            out[iy0:iy1, ix0:ix1] = arr

    bad = ~np.isfinite(out) | (out < -500.0) | (out > 9000.0)
    if np.any(bad):
        fill = float(np.median(out[~bad]))
        out[bad] = fill
    return out


def fetch_imagery_grid(
    xmin: float,
    ymin: float,
    extent_m: float,
    size: int,
    sr: str,
    tag: str,
    tiles: int = 4,
    cache_dir: pathlib.Path = CACHE_DIR,
) -> np.ndarray:
    """Fetches a `size x size x 3` uint8 RGB satellite orthophoto mosaic (row 0 = north)."""
    edges = np.linspace(0, size, tiles + 1, dtype=int)
    texel_m = extent_m / size
    out = np.zeros((size, size, 3), dtype=np.uint8)

    def fetch_tile(tx: int, ty: int) -> tuple[int, int, int, int, np.ndarray]:
        ix0, ix1 = int(edges[tx]), int(edges[tx + 1])
        iy0, iy1 = int(edges[ty]), int(edges[ty + 1])
        tw, th = ix1 - ix0, iy1 - iy0
        tx0 = xmin + ix0 * texel_m
        tx1 = xmin + ix1 * texel_m
        ty_north = (ymin + extent_m) - iy0 * texel_m
        ty_south = (ymin + extent_m) - iy1 * texel_m
        params = {
            "bbox": f"{tx0:.3f},{ty_south:.3f},{tx1:.3f},{ty_north:.3f}",
            "bboxSR": sr,
            "imageSR": sr,
            "size": f"{tw},{th}",
            "format": "png24",
            "f": "image",
        }
        sig = hashlib.sha256(f"{params['bbox']}|{tw}x{th}|{sr}".encode()).hexdigest()[:12]
        key = f"img_{tag}_t{tx}_{ty}_{sig}.png"
        raw = cached_fetch(IMAGERY_ENDPOINT, params, f"USGSImagery {tag} ({tx},{ty})", key, cache_dir)
        im = Image.open(io.BytesIO(raw)).convert("RGB")
        if im.size != (tw, th):
            im = im.resize((tw, th), Image.Resampling.BILINEAR)
        return ix0, ix1, iy0, iy1, np.array(im, dtype=np.uint8)

    with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
        futs = [pool.submit(fetch_tile, tx, ty) for ty in range(tiles) for tx in range(tiles)]
        for fut in concurrent.futures.as_completed(futs):
            ix0, ix1, iy0, iy1, arr = fut.result()
            out[iy0:iy1, ix0:ix1, :] = arr
    return out


def smoothstep(edge0: float, edge1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - edge0) / max(edge1 - edge0, 1e-6), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def avg_ceil_u16(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    """Matches Rust `((u32::from(a) + u32::from(b)).div_ceil(2)) as u16` in lod.rs."""
    return ((a.astype(np.uint32) + b.astype(np.uint32) + 1) // 2).astype(np.uint16)


def eval_outer_triangulated_on_core(outer_dem: np.ndarray) -> np.ndarray:
    """Evaluates outer_dem's NW-SE triangulated surface at every 20 m core sample."""
    n = HEIGHT_SIZE
    idx = np.arange(n, dtype=np.int32)
    cell_i = np.minimum(idx // 4, CORE_CELLS_IN_OUTER - 1)
    cell_j = np.minimum(idx // 4, CORE_CELLS_IN_OUTER - 1)
    u = (idx - cell_i * 4).astype(np.float32) * 0.25
    v = (idx - cell_j * 4).astype(np.float32) * 0.25

    oi = CORE_OFFSET_CELLS + cell_i
    oj = CORE_OFFSET_CELLS + cell_j
    oi2d, oj2d = np.meshgrid(oi, oj)
    u2d, v2d = np.meshgrid(u, v)

    ha = outer_dem[oj2d, oi2d]
    hb = outer_dem[oj2d, oi2d + 1]
    hc = outer_dem[oj2d + 1, oi2d]
    hd = outer_dem[oj2d + 1, oi2d + 1]

    # Exact NW-SE split matching Heightfield::height_at and lod.rs:
    # u >= v -> triangle (a, b, d), else triangle (a, c, d).
    return np.where(
        u2d >= v2d,
        ha + (hb - ha) * u2d + (hd - hb) * v2d,
        ha + (hc - ha) * v2d + (hd - hc) * u2d,
    ).astype(np.float32)


def enforce_core_border_halving(q_core: np.ndarray) -> None:
    """Sets intermediate 20 m core border samples via div_ceil(2) halving from 80 m samples."""
    def fix_line(line: np.ndarray) -> None:
        a = line[0:-1:4]
        b = line[4::4]
        m = avg_ceil_u16(a, b)
        line[2::4] = m
        line[1::4] = avg_ceil_u16(a, m)
        line[3::4] = avg_ceil_u16(m, b)

    fix_line(q_core[0, :])
    fix_line(q_core[-1, :])
    fix_line(q_core[:, 0])
    fix_line(q_core[:, -1])


def assert_height_invariants(
    q_core: np.ndarray, q_outer: np.ndarray, min_m: float, max_m: float
) -> None:
    """Verifies exact core/outer sample agreement and border halving invariants."""
    core_sub = q_core[::4, ::4]
    outer_sub = q_outer[
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
    ]
    assert np.array_equal(core_sub, outer_sub), "Outer samples inside core do not match core[::4, ::4]"

    quantum = (max_m - min_m) / 65535.0
    max_border_err_m = 0.0
    for name, line in [
        ("north", q_core[0, :]),
        ("south", q_core[-1, :]),
        ("west", q_core[:, 0]),
        ("east", q_core[:, -1]),
    ]:
        a = line[0:-1:4]
        b = line[4::4]
        m = avg_ceil_u16(a, b)
        assert np.array_equal(line[2::4], m), f"{name} border L1 midpoints fail div_ceil(2)"
        assert np.array_equal(line[1::4], avg_ceil_u16(a, m)), f"{name} border L0 q1 fails div_ceil(2)"
        assert np.array_equal(line[3::4], avg_ceil_u16(m, b)), f"{name} border L0 q3 fails div_ceil(2)"
        # Check linear deviation from outer straight line at 20 m steps
        for frac, sub in [(0.25, line[1::4]), (0.5, line[2::4]), (0.75, line[3::4])]:
            lin = a.astype(np.float64) * (1.0 - frac) + b.astype(np.float64) * frac
            err = float(np.max(np.abs(sub.astype(np.float64) - lin))) * quantum
            max_border_err_m = max(max_border_err_m, err)
    assert max_border_err_m < 0.1, f"Border linear deviation {max_border_err_m:.4f} m >= 0.1 m"
    print(f"      Height invariants OK (shared 513^2 exact, max border linear dev {max_border_err_m*100:.2f} cm)")


def flatten_runway_in_dem(
    dem: np.ndarray,
    extent_m: float,
    cx: float,
    cz: float,
    elev: float,
    heading_deg: float,
    length_m: float,
    width_m: float,
) -> np.ndarray:
    """Flattens a modern fighter airbase runway & apron smoothly into the DEM."""
    n = dem.shape[0]
    coords = np.linspace(-extent_m * 0.5, extent_m * 0.5, n, dtype=np.float64)
    xx, zz = np.meshgrid(coords, coords)
    rad = math.radians(heading_deg)
    fx, fz = math.sin(rad), -math.cos(rad)
    rx, rz = math.cos(rad), math.sin(rad)
    dx, dz = xx - cx, zz - cz
    along = dx * fx + dz * fz
    across = dx * rx + dz * rz

    half_len = length_m * 0.5 + 120.0
    left_w = width_m * 0.5 + 60.0
    right_w = width_m * 0.5 + 240.0
    dist_along = np.maximum(np.abs(along) - half_len, 0.0)
    dist_across = np.maximum(np.maximum(-across - left_w, across - right_w), 0.0)
    dist = np.hypot(dist_along, dist_across)
    blend = 1.0 - smoothstep(0.0, 260.0, dist)
    return (dem * (1.0 - blend) + elev * blend).astype(np.float32)


def paint_airbase_on_albedo(
    rgb: np.ndarray,
    alpha: np.ndarray,
    extent_m: float,
    cx: float,
    cz: float,
    heading_deg: float,
    length_m: float,
    width_m: float,
) -> None:
    """Paints a modern military runway, threshold markings, taxiway and concrete apron."""
    n = rgb.shape[0]
    texel = extent_m / n
    rad_m = length_m * 0.65 + 400.0
    i0 = max(0, int((cx - rad_m + extent_m * 0.5) / texel))
    i1 = min(n, int((cx + rad_m + extent_m * 0.5) / texel) + 1)
    j0 = max(0, int((cz - rad_m + extent_m * 0.5) / texel))
    j1 = min(n, int((cz + rad_m + extent_m * 0.5) / texel) + 1)

    xs = -extent_m * 0.5 + (np.arange(i0, i1) + 0.5) * texel
    zs = -extent_m * 0.5 + (np.arange(j0, j1) + 0.5) * texel
    xx, zz = np.meshgrid(xs, zs)

    rad = math.radians(heading_deg)
    fx, fz = math.sin(rad), -math.cos(rad)
    rx, rz = math.cos(rad), math.sin(rad)
    dx, dz = xx - cx, zz - cz
    along = dx * fx + dz * fz
    across = dx * rx + dz * rz

    sub_rgb = rgb[j0:j1, i0:i1].astype(np.float32)
    sub_a = alpha[j0:j1, i0:i1]

    pad = (
        (np.abs(along) <= length_m * 0.5 + 140.0)
        & (across >= -width_m * 0.5 - 50.0)
        & (across <= width_m * 0.5 + 230.0)
    )
    sub_rgb[pad] = sub_rgb[pad] * 0.55 + np.array([118.0, 112.0, 102.0]) * 0.45
    sub_a[pad] = 128

    taxiway = (np.abs(along) <= length_m * 0.5) & (np.abs(across - 125.0) <= 12.0)
    connectors = (
        ((np.abs(np.abs(along) - length_m * 0.48) <= 14.0) | (np.abs(along) <= 14.0))
        & (across >= width_m * 0.5)
        & (across <= 135.0)
    )
    apron = (np.abs(along) <= 320.0) & (across >= 135.0) & (across <= 215.0)
    concrete = taxiway | connectors | apron
    sub_rgb[concrete] = np.array([154.0, 152.0, 146.0])
    sub_a[concrete] = 128

    rwy_w = max(width_m, 54.0)
    rwy_along = 1.0 - smoothstep(length_m * 0.5 - 8.0, length_m * 0.5 + 8.0, np.abs(along))
    rwy_across = 1.0 - smoothstep(rwy_w * 0.5 - 6.0, rwy_w * 0.5 + 6.0, np.abs(across))
    rwy_mask = rwy_along * rwy_across
    asphalt = np.array([54.0, 56.0, 60.0], dtype=np.float32)
    sub_rgb = sub_rgb * (1.0 - rwy_mask[:, :, None]) + asphalt * rwy_mask[:, :, None]

    tdz = (
        (np.abs(np.abs(along) - (length_m * 0.5 - 380.0)) <= 180.0)
        & (np.abs(across) <= 14.0)
        & (rwy_mask > 0.5)
    )
    sub_rgb[tdz] = sub_rgb[tdz] * 0.78

    thresh = (
        (np.abs(np.abs(along) - (length_m * 0.5 - 45.0)) <= 22.0)
        & (np.abs(across) <= rwy_w * 0.36)
    )
    center_line = (
        (np.abs(across) <= 5.5)
        & (np.abs(along) <= length_m * 0.5 - 110.0)
        & ((np.floor((along + 5000.0) / 80.0) % 2) == 0)
    )
    sub_rgb[thresh] = sub_rgb[thresh] * 0.25 + np.array([218.0, 218.0, 214.0]) * 0.75
    sub_rgb[center_line] = sub_rgb[center_line] * 0.45 + np.array([196.0, 196.0, 192.0]) * 0.55
    sub_a[rwy_mask > 0.4] = 128

    rgb[j0:j1, i0:i1] = np.clip(sub_rgb, 0, 255).astype(np.uint8)
    alpha[j0:j1, i0:i1] = sub_a


def compute_normals_and_ao(dem: np.ndarray, spacing_m: float, steps: list[int]) -> np.ndarray:
    """Computes smooth surface normals (R=nx, G=nz) and multi-direction horizon AO (B)."""
    h, w = dem.shape
    gx = np.zeros_like(dem, dtype=np.float32)
    gz = np.zeros_like(dem, dtype=np.float32)
    gx[:, 1:-1] = (dem[:, 2:] - dem[:, :-2]) / (2.0 * spacing_m)
    gx[:, 0] = (dem[:, 1] - dem[:, 0]) / spacing_m
    gx[:, -1] = (dem[:, -1] - dem[:, -2]) / spacing_m
    gz[1:-1, :] = (dem[2:, :] - dem[:-2, :]) / (2.0 * spacing_m)
    gz[0, :] = (dem[1, :] - dem[0, :]) / spacing_m
    gz[-1, :] = (dem[-1, :] - dem[-2, :]) / spacing_m

    inv_len = 1.0 / np.sqrt(gx * gx + gz * gz + 1.0)
    nx = -gx * inv_len
    nz = -gz * inv_len

    n_dirs = 12
    visible = np.zeros_like(dem, dtype=np.float32)
    ys = np.arange(h, dtype=np.int32)
    xs = np.arange(w, dtype=np.int32)

    for k in range(n_dirs):
        ang = (k + 0.5) * (2.0 * math.pi / n_dirs)
        dx, dy = math.cos(ang), math.sin(ang)
        max_sin = np.zeros_like(dem, dtype=np.float32)
        for st in steps:
            ox = int(round(dx * st))
            oy = int(round(dy * st))
            if ox == 0 and oy == 0:
                continue
            dist = math.hypot(ox, oy) * spacing_m
            sy = np.clip(ys + oy, 0, h - 1)
            sx = np.clip(xs + ox, 0, w - 1)
            dh = dem[np.ix_(sy, sx)] - dem
            sin_t = dh / np.sqrt(dh * dh + dist * dist)
            np.maximum(max_sin, sin_t, out=max_sin)
        visible += 1.0 - max_sin * max_sin

    ao = np.clip(visible / n_dirs, 0.0, 1.0)
    ao = np.power(ao, 1.15)

    out = np.empty((h, w, 4), dtype=np.uint8)
    out[:, :, 0] = np.clip(np.round((nx * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    out[:, :, 1] = np.clip(np.round((nz * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    out[:, :, 2] = np.clip(np.round(ao * 255.0), 0, 255).astype(np.uint8)
    out[:, :, 3] = 255
    return out


def match_nevada_border_color(rgb: np.ndarray) -> np.ndarray:
    """Matches the Nevada NAIP imagery tint/contrast in the NE corner to California
    across the oblique CA/NV state line (linear-light mean/std transfer)."""
    n = rgb.shape[0]
    scale = n / 4096.0
    # Oblique CA/NV border fitted to the 4096x4096 outer mosaic: x = 1.068669*y + 2800.86
    m = 1.068669
    c = 2800.86 * scale
    inv_norm = 1.0 / math.hypot(1.0, m)

    # Restrict work to the NE sub-rectangle containing the border + 100 px margin.
    y1 = min(n, int(math.ceil((n - c) / m)) + int(120 * scale))
    x0 = max(0, int(math.floor(c)) - int(120 * scale))
    if y1 <= 0 or x0 >= n:
        return rgb

    yy, xx = np.mgrid[0:y1, x0:n]
    signed = (xx.astype(np.float32) - (m * yy.astype(np.float32) + c)) * inv_norm

    sub = rgb[0:y1, x0:n].astype(np.float32) / 255.0
    lin = np.power(np.clip(sub, 0.0, 1.0), 2.2)

    # Measure colour statistics in clean strips along both sides of the border.
    band_lo, band_hi = 8.0 * scale, 80.0 * scale
    ca_mask = (signed > -band_hi) & (signed < -band_lo)
    nv_mask = (signed > band_lo) & (signed < band_hi)
    if np.count_nonzero(ca_mask) < 500 or np.count_nonzero(nv_mask) < 500:
        return rgb

    ca_mean = lin[ca_mask].mean(axis=0)
    ca_std = np.maximum(lin[ca_mask].std(axis=0), 1e-4)
    nv_mean = lin[nv_mask].mean(axis=0)
    nv_std = np.maximum(lin[nv_mask].std(axis=0), 1e-4)

    gain = ca_std / nv_std
    matched = np.clip((lin - nv_mean) * gain + ca_mean, 0.0, 1.0)
    # Feather smoothly over +/- 4 px across the border so no hard step remains.
    feather = 4.0 * scale
    w = smoothstep(-feather, feather, signed)[:, :, None]
    out_lin = lin * (1.0 - w) + matched * w
    out_srgb = np.power(np.clip(out_lin, 0.0, 1.0), 1.0 / 2.2)

    out = rgb.copy()
    out[0:y1, x0:n] = np.clip(np.round(out_srgb * 255.0), 0, 255).astype(np.uint8)
    print(
        f"      Matched CA/NV border colour (gain [{gain[0]:.2f}, {gain[1]:.2f}, {gain[2]:.2f}], "
        f"blue mean {nv_mean[2]:.3f} -> {ca_mean[2]:.3f})"
    )
    return out


def grade_albedo_and_landuse(
    rgb: np.ndarray,
    dem: np.ndarray,
    normal_ao: np.ndarray,
    extent_m: float,
    classify_base_m: float,
    edge_blend_m: float,
    distant_plain_override: np.ndarray | None = None,
    raw_dem_for_classify: np.ndarray | None = None,
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Grades raw satellite RGB to Sortie's art-bible albedo, builds material alpha and landuse."""
    n = rgb.shape[0]
    cls_dem = raw_dem_for_classify if raw_dem_for_classify is not None else dem
    dem_hi = np.array(
        Image.fromarray(cls_dem).resize((n, n), Image.Resampling.BILINEAR), dtype=np.float32
    )
    if raw_dem_for_classify is not None:
        # Compute unblended slope so 12 km outer-edge flattening never creates false lakes.
        spacing = extent_m / (cls_dem.shape[0] - 1)
        gy, gx = np.gradient(cls_dem, spacing)
        ny_raw = 1.0 / np.sqrt(gx * gx + gy * gy + 1.0)
        ny_hi = np.array(
            Image.fromarray(ny_raw.astype(np.float32)).resize((n, n), Image.Resampling.BILINEAR),
            dtype=np.float32,
        )
    else:
        nx = (normal_ao[:, :, 0].astype(np.float32) / 255.0) * 2.0 - 1.0
        nz = (normal_ao[:, :, 1].astype(np.float32) / 255.0) * 2.0 - 1.0
        ny = np.sqrt(np.clip(1.0 - nx * nx - nz * nz, 0.0, 1.0))
        ny_hi = np.array(
            Image.fromarray(ny).resize((n, n), Image.Resampling.BILINEAR), dtype=np.float32
        )
    slope = 1.0 - ny_hi

    col = rgb.astype(np.float32) / 255.0
    r, g, b = col[:, :, 0], col[:, :, 1], col[:, :, 2]
    luma = 0.2126 * r + 0.7152 * g + 0.0722 * b

    ao_hi = (
        np.array(
            Image.fromarray(normal_ao[:, :, 2]).resize((n, n), Image.Resampling.BILINEAR),
            dtype=np.float32,
        )
        / 255.0
    )

    # Exclude dark green conifer/chaparral from flat-valley water classification.
    not_green_veg = ~((g > r * 1.02) & (g > b * 1.03))
    valley_water = (
        (dem_hi < classify_base_m + 180.0)
        & (ny_hi > 0.992)
        & (luma < 0.28)
        & (b >= r * 0.96)
        & (g < 0.34)
        & not_green_veg
    )
    alpine_tarn = (
        (dem_hi >= classify_base_m + 180.0)
        & (ny_hi > 0.997)
        & (ao_hi > 0.78)
        & (luma < 0.20)
        & (b > r + 0.04)
        & (b > g + 0.01)
    )
    is_water = valley_water | alpine_tarn
    is_snow = (dem_hi > 2850.0) & (luma > 0.62) & (np.abs(r - b) < 0.14)
    is_forest = (
        (~is_water)
        & (~is_snow)
        & (g > r * 1.01)
        & (g > b * 1.03)
        & (luma < 0.42)
    )
    is_rock = (~is_water) & (~is_snow) & (~is_forest) & ((slope > 0.09) | (dem_hi > 2650.0))

    lin = np.power(np.clip(col, 0.0, 1.0), 2.2)
    lift = 1.0 + 0.18 * (1.0 - ao_hi[:, :, None])
    lin = lin * lift
    luma_lin = (
        0.2126 * lin[:, :, 0] + 0.7152 * lin[:, :, 1] + 0.0722 * lin[:, :, 2]
    )[:, :, None]
    lin = luma_lin + (lin - luma_lin) * 1.14
    lin = np.clip(lin * 0.94 + 0.0015, 0.0, 0.92)
    water_rgb = np.array([0.020, 0.048, 0.064], dtype=np.float32)
    lin[is_water] = lin[is_water] * 0.30 + water_rgb * 0.70

    graded_srgb = np.power(np.clip(lin, 0.0, 1.0), 1.0 / 2.2)

    if distant_plain_override is not None:
        plain_f = distant_plain_override
    else:
        # Median of open (non-water, non-forest) border pixels so the western
        # conifer edge does not drag distant_plain dark muddy brown.
        open_mask = (~is_water) & (~is_forest)
        border_mask = np.zeros((n, n), dtype=bool)
        border_mask[:96, :] = True
        border_mask[-96:, :] = True
        border_mask[:, :96] = True
        border_mask[:, -96:] = True
        sel = border_mask & open_mask
        if np.any(sel):
            plain_f = np.median(graded_srgb[sel], axis=0).astype(np.float32)
        else:
            plain_f = np.median(graded_srgb[border_mask], axis=0).astype(np.float32)

    alpha = np.full((n, n), 128.0, dtype=np.float32)
    alpha[is_rock] = 64.0
    alpha[is_snow] = 200.0
    alpha[is_forest] = 255.0
    alpha[is_water] = 0.0

    if edge_blend_m > 0.0:
        texel = extent_m / n
        coords = (np.arange(n, dtype=np.float32) + 0.5) * texel
        dist_edge = np.minimum(
            np.minimum(coords, extent_m - coords)[None, :],
            np.minimum(coords, extent_m - coords)[:, None],
        )
        edge_t = smoothstep(0.0, edge_blend_m, dist_edge)
        graded_srgb = (
            plain_f[None, None, :] * (1.0 - edge_t[:, :, None])
            + graded_srgb * edge_t[:, :, None]
        )
        alpha = 128.0 + (alpha - 128.0) * edge_t

    albedo_rgba = np.empty((n, n, 4), dtype=np.uint8)
    albedo_rgba[:, :, :3] = np.clip(np.round(graded_srgb * 255.0), 0, 255).astype(np.uint8)
    albedo_rgba[:, :, 3] = np.clip(np.round(alpha), 0, 255).astype(np.uint8)

    lu = np.full((n, n), 10, dtype=np.uint8)
    lu[is_rock | is_snow] = 11
    lu[is_forest] = 9
    lu[is_water] = 15

    return albedo_rgba, lu, plain_f


def blend_core_maps_to_outer(
    core_albedo: np.ndarray,
    outer_albedo: np.ndarray,
    core_normal_ao: np.ndarray,
    outer_normal_ao: np.ndarray,
    blend_m: float,
) -> None:
    """Blends the outer `blend_m` band of core albedo/material and normals/AO into outer maps."""
    # 1. Albedo + material alpha (4096x4096): core spans outer pixels [1536..2560)
    n_alb = core_albedo.shape[0]
    o0 = (CORE_OFFSET_CELLS * ALBEDO_SIZE) // (HEIGHT_SIZE - 1)  # 1536
    o1 = ((CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER) * ALBEDO_SIZE) // (HEIGHT_SIZE - 1)  # 2560
    outer_crop_alb = Image.fromarray(outer_albedo[o0:o1, o0:o1], mode="RGBA").resize(
        (n_alb, n_alb), Image.Resampling.BILINEAR
    )
    outer_up_alb = np.array(outer_crop_alb, dtype=np.float32)

    texel = CORE_EXTENT_M / n_alb
    coords = (np.arange(n_alb, dtype=np.float32) + 0.5) * texel
    dist_edge = np.minimum(
        np.minimum(coords, CORE_EXTENT_M - coords)[None, :],
        np.minimum(coords, CORE_EXTENT_M - coords)[:, None],
    )
    t_alb = smoothstep(0.0, blend_m, dist_edge)[:, :, None]

    # Blend RGB in linear light, alpha linearly
    c_lin = np.power(core_albedo[:, :, :3].astype(np.float32) / 255.0, 2.2)
    o_lin = np.power(outer_up_alb[:, :, :3] / 255.0, 2.2)
    b_rgb = np.power(np.clip(o_lin * (1.0 - t_alb) + c_lin * t_alb, 0.0, 1.0), 1.0 / 2.2)
    b_a = outer_up_alb[:, :, 3] * (1.0 - t_alb[:, :, 0]) + core_albedo[:, :, 3].astype(np.float32) * t_alb[:, :, 0]
    core_albedo[:, :, :3] = np.clip(np.round(b_rgb * 255.0), 0, 255).astype(np.uint8)
    core_albedo[:, :, 3] = np.clip(np.round(b_a), 0, 255).astype(np.uint8)

    # 2. Normals + AO (2049x2049): core samples sit on outer samples [768..=1280]
    n_surf = core_normal_ao.shape[0]
    outer_sub = outer_normal_ao[
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
    ].astype(np.float32)
    # Exact vertex-aligned bilinear interpolation from 513x513 to 2049x2049
    idx = np.arange(n_surf, dtype=np.int32)
    ci = np.minimum(idx // 4, CORE_CELLS_IN_OUTER - 1)
    f = (idx - ci * 4).astype(np.float32) * 0.25
    ci_x, ci_y = np.meshgrid(ci, ci)
    fx, fy = np.meshgrid(f, f)
    fx = fx[:, :, None]
    fy = fy[:, :, None]
    top = outer_sub[ci_y, ci_x] * (1.0 - fx) + outer_sub[ci_y, ci_x + 1] * fx
    bot = outer_sub[ci_y + 1, ci_x] * (1.0 - fx) + outer_sub[ci_y + 1, ci_x + 1] * fx
    outer_up_surf = top * (1.0 - fy) + bot * fy

    s_coords = np.linspace(0.0, CORE_EXTENT_M, n_surf, dtype=np.float32)
    s_edge = np.minimum(
        np.minimum(s_coords, CORE_EXTENT_M - s_coords)[None, :],
        np.minimum(s_coords, CORE_EXTENT_M - s_coords)[:, None],
    )
    t_surf = smoothstep(0.0, blend_m, s_edge)[:, :, None]
    blended_surf = outer_up_surf * (1.0 - t_surf) + core_normal_ao.astype(np.float32) * t_surf
    core_normal_ao[:, :, :] = np.clip(np.round(blended_surf), 0, 255).astype(np.uint8)


def fetch_polyhaven_detail_pack(cache_dir: pathlib.Path = CACHE_DIR) -> np.ndarray:
    """Downloads 4 Poly Haven CC0 1k diffuse textures (cached) and packs RGBA detail map."""
    out = np.full((DETAIL_SIZE, DETAIL_SIZE, 4), 128, dtype=np.uint8)
    order = ["rock", "grass", "sand", "snow"]
    for ch, key in enumerate(order):
        asset = DETAIL_ASSETS[key]
        cache_path = cache_dir / f"polyhaven_{asset}_1k.bin"
        if cache_path.is_file() and cache_path.stat().st_size > 512:
            raw = cache_path.read_bytes()
        else:
            meta = requests.get(POLYHAVEN_FILES_API.format(asset=asset), timeout=30).json()
            diff = meta["Diffuse"]["1k"]
            fmt = "jpg" if "jpg" in diff else "png"
            url = diff[fmt]["url"]
            print(f"      Detail [{key}] <- {url}")
            raw = cached_fetch(url, {}, f"PolyHaven {asset}", cache_path.name, cache_dir)
        im = Image.open(io.BytesIO(raw)).convert("L").resize(
            (DETAIL_SIZE, DETAIL_SIZE), Image.Resampling.LANCZOS
        )
        lum = np.array(im, dtype=np.float32) / 255.0
        centered = (lum - float(lum.mean())) / max(float(lum.std()) * 2.6, 0.08)
        out[:, :, ch] = np.clip(np.round((0.5 + 0.5 * np.tanh(centered)) * 255.0), 0, 255).astype(
            np.uint8
        )
    return out


def render_shaded_preview(
    albedo_rgba: np.ndarray, normal_ao: np.ndarray, out_size: int = 1024
) -> Image.Image:
    """Renders a top-down lit preview image (albedo * sun + AO) at `out_size`."""
    alb = np.array(
        Image.fromarray(albedo_rgba[:, :, :3], mode="RGB").resize(
            (out_size, out_size), Image.Resampling.BILINEAR
        ),
        dtype=np.float32,
    ) / 255.0
    surf = np.array(
        Image.fromarray(normal_ao, mode="RGBA").resize(
            (out_size, out_size), Image.Resampling.BILINEAR
        ),
        dtype=np.float32,
    )
    nx = (surf[:, :, 0] / 255.0) * 2.0 - 1.0
    nz = (surf[:, :, 1] / 255.0) * 2.0 - 1.0
    ny = np.sqrt(np.clip(1.0 - nx * nx - nz * nz, 0.0, 1.0))
    ao = surf[:, :, 2] / 255.0
    sun = np.array([0.78, 0.47, 0.41], dtype=np.float32)
    sun /= np.linalg.norm(sun)
    ndotl = np.clip(nx * sun[0] + ny * sun[1] + nz * sun[2], 0.0, 1.0)
    lin = np.power(alb, 2.2) * (0.95 * ndotl[:, :, None] + 0.35 * ao[:, :, None])
    srgb = np.power(np.clip(lin, 0.0, 1.0), 1.0 / 2.2)
    return Image.fromarray(np.clip(np.round(srgb * 255.0), 0, 255).astype(np.uint8), mode="RGB")


def render_landuse_preview(lu: np.ndarray, out_size: int = 1024) -> Image.Image:
    """Colour-coded land-use preview: blue=water, green=forest, grey=rock, tan=scrub."""
    small = np.array(
        Image.fromarray(lu, mode="L").resize((out_size, out_size), Image.Resampling.NEAREST)
    )
    rgb = np.zeros((out_size, out_size, 3), dtype=np.uint8)
    rgb[small == 10] = [190, 175, 145]  # Scrub
    rgb[small == 11] = [135, 135, 140]  # Rock/snow
    rgb[small == 9] = [45, 120, 55]     # Conifer
    rgb[small == 15] = [30, 100, 220]   # Water
    return Image.fromarray(rgb, mode="RGB")


def write_terrain_ron(
    path: pathlib.Path,
    name: str,
    min_m: float,
    max_m: float,
    base_level_m: float,
    distant_plain: tuple[int, int, int],
    airbase: tuple[float, float, float, float, float, float],
) -> None:
    cx, cz, elev, hdg, length, width = airbase
    dp = f"({distant_plain[0]}, {distant_plain[1]}, {distant_plain[2]})"
    ron = f"""TerrainDesc(
    name: "{name}",
    provenance: "Real-world U.S. Geological Survey 3DEP Elevation & USGS The National Map Imagery (Sierra Nevada, Owens Valley, Inyo & White Mountains, CA/NV; UTM 11N EPSG:26911 core 376000..416960 E, 4044000..4084960 N; outer 314560..478400 E, 3982560..4146400 N). U.S. Federal Public Domain (17 U.S.C. 105). Baked offline by scripts/fetch_terrain.py.",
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
    )),
    base_level_m: {base_level_m:.1f},
    edge_blend_m: {OUTER_EDGE_BLEND_M:.1f},
    free_flight: FreeFlightStart(
        x_m: 11800.0,
        altitude_m: 1520.0,
        z_m: 10600.0,
        heading_deg: 326.0,
        speed_mps: 250.0,
    ),
    sky: HighDesert,
    airfields: [
        AirfieldDesc(
            name: "Sierra Range AFB (RWY 16/34)",
            center_x_m: {cx:.1f},
            center_z_m: {cz:.1f},
            elevation_m: {elev:.1f},
            heading_deg: {hdg:.1f},
            length_m: {length:.1f},
            width_m: {width:.1f},
        ),
    ],
    palette: LandPalette(
        classes: {{
            Pasture: ClassStyle(albedo: (110, 118, 86), variation: 0.08, mottle: 0.1),
            Meadow: ClassStyle(albedo: (94, 110, 74), variation: 0.08, mottle: 0.1),
            Wheat: ClassStyle(albedo: (158, 144, 114), variation: 0.08, mottle: 0.08),
            Barley: ClassStyle(albedo: (164, 152, 122), variation: 0.08, mottle: 0.08),
            Ploughed: ClassStyle(albedo: (128, 110, 92), variation: 0.1, mottle: 0.1),
            Fallow: ClassStyle(albedo: (148, 134, 110), variation: 0.08, mottle: 0.1),
            RootCrop: ClassStyle(albedo: (84, 100, 68), variation: 0.08, mottle: 0.1),
            Hedgerow: ClassStyle(albedo: (58, 70, 48), variation: 0.06, mottle: 0.15),
            Deciduous: ClassStyle(albedo: (64, 78, 52), variation: 0.08, mottle: 0.2),
            Conifer: ClassStyle(albedo: (48, 62, 46), variation: 0.06, mottle: 0.2),
            Scrub: ClassStyle(albedo: {dp}, variation: 0.1, mottle: 0.16),
            Rock: ClassStyle(albedo: (136, 132, 124), variation: 0.08, mottle: 0.18),
            Orchard: ClassStyle(albedo: (82, 96, 62), variation: 0.06, mottle: 0.18),
            Village: ClassStyle(albedo: (132, 124, 114), variation: 0.12, mottle: 0.18),
            Road: ClassStyle(albedo: (96, 94, 90), variation: 0.04, mottle: 0.06),
            Water: ClassStyle(albedo: (34, 52, 62), variation: 0.02, mottle: 0.02),
        }},
        distant_plain: {dp},
    ),
)
"""
    path.write_text(ron, encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description="Fetch and bake 164 km real-world USGS terrain for Sortie.")
    parser.add_argument("--out", type=pathlib.Path, default=pathlib.Path("data/terrain/sierra"))
    parser.add_argument("--name", default="Sierra Range")
    parser.add_argument("--preview", type=pathlib.Path, default=None, help="Directory for shaded/debug previews")
    parser.add_argument("--cache", type=pathlib.Path, default=CACHE_DIR)
    parser.add_argument("--skip-detail", action="store_true", help="Copy existing detail.png if present")
    args = parser.parse_args()

    out_dir: pathlib.Path = args.out
    out_dir.mkdir(parents=True, exist_ok=True)
    t0 = time.time()

    print("[1/7] Fetching USGS 3DEP elevation (core 40.96 km @ 20 m + outer 163.84 km @ 80 m)...")
    core_dem = fetch_dem_grid(
        CORE_XMIN, CORE_YMIN, CORE_EXTENT_M, HEIGHT_SIZE, DEFAULT_SR, "core", tiles=4, cache_dir=args.cache
    )
    outer_dem = fetch_dem_grid(
        OUTER_XMIN, OUTER_YMIN, OUTER_EXTENT_M, HEIGHT_SIZE, DEFAULT_SR, "outer", tiles=4, cache_dir=args.cache
    )
    print(
        f"      Core DEM : {core_dem.min():.1f}..{core_dem.max():.1f} m\n"
        f"      Outer DEM: {outer_dem.min():.1f}..{outer_dem.max():.1f} m ({time.time() - t0:.1f}s)"
    )

    print("[2/7] Flattening fixed airbase, blending outer 12 km edge, and stitching core/outer heights...")
    core_dem = flatten_runway_in_dem(
        core_dem,
        CORE_EXTENT_M,
        AIRBASE_X_M,
        AIRBASE_Z_M,
        AIRBASE_ELEV_M,
        AIRBASE_HDG_DEG,
        AIRBASE_LEN_M,
        AIRBASE_WID_M,
    )

    # Distant plain must stay at or below the lowest interior ground so sky.frag
    # never draws sky below the horizon when flying low over deep basins.
    lowest_ground = min(float(core_dem.min()), float(outer_dem.min()))
    base_level_m = float(math.floor((lowest_ground - 5.0) / 10.0) * 10.0)
    print(f"      Lowest interior ground: {lowest_ground:.1f} m -> base_level_m = {base_level_m:.1f} m")

    outer_dem_raw = outer_dem.copy()

    # Blend outer 12 km of the full 163.84 km map down to base_level_m.
    o_coords = np.linspace(0.0, OUTER_EXTENT_M, HEIGHT_SIZE, dtype=np.float32)
    o_edge = np.minimum(
        np.minimum(o_coords, OUTER_EXTENT_M - o_coords)[None, :],
        np.minimum(o_coords, OUTER_EXTENT_M - o_coords)[:, None],
    )
    o_blend = smoothstep(0.0, OUTER_EDGE_BLEND_M, o_edge)
    outer_dem = (base_level_m * (1.0 - o_blend) + outer_dem * o_blend).astype(np.float32)

    # Copy every 4th core sample into outer so core and outer share exact heights inside core.
    outer_dem[
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
    ] = core_dem[::4, ::4]

    # Ease core into outer triangulated surface over the last 640 m inside the core border.
    outer_surf_on_core = eval_outer_triangulated_on_core(outer_dem)
    c_coords = np.linspace(0.0, CORE_EXTENT_M, HEIGHT_SIZE, dtype=np.float32)
    c_edge = np.minimum(
        np.minimum(c_coords, CORE_EXTENT_M - c_coords)[None, :],
        np.minimum(c_coords, CORE_EXTENT_M - c_coords)[:, None],
    )
    c_blend = smoothstep(0.0, CORE_HEIGHT_BLEND_M, c_edge)
    core_dem = (outer_surf_on_core * (1.0 - c_blend) + core_dem * c_blend).astype(np.float32)

    # Shared min_m / max_m for both heightfields.
    min_m = float(math.floor((min(float(core_dem.min()), float(outer_dem.min())) - 20.0) / 10.0) * 10.0)
    max_m = float(math.ceil((max(float(core_dem.max()), float(outer_dem.max())) + 20.0) / 10.0) * 10.0)
    inv_span = 65535.0 / (max_m - min_m)
    q_core = np.clip(np.round((core_dem - min_m) * inv_span), 0, 65535).astype(np.uint16)
    q_outer = np.clip(np.round((outer_dem - min_m) * inv_span), 0, 65535).astype(np.uint16)
    q_outer[
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
        CORE_OFFSET_CELLS : CORE_OFFSET_CELLS + CORE_CELLS_IN_OUTER + 1,
    ] = q_core[::4, ::4]
    enforce_core_border_halving(q_core)
    assert_height_invariants(q_core, q_outer, min_m, max_m)

    # Dequantise so normals/AO match the exact shipped 16-bit heights.
    quantum = (max_m - min_m) / 65535.0
    core_dem_q = (min_m + q_core.astype(np.float32) * quantum).astype(np.float32)
    outer_dem_q = (min_m + q_outer.astype(np.float32) * quantum).astype(np.float32)

    Image.frombytes("I;16", (HEIGHT_SIZE, HEIGHT_SIZE), q_core.tobytes()).save(
        out_dir / "height.png", compress_level=6
    )
    Image.frombytes("I;16", (HEIGHT_SIZE, HEIGHT_SIZE), q_outer.tobytes()).save(
        out_dir / "outer_height.png", compress_level=6
    )
    print(f"      Wrote height.png & outer_height.png ({min_m:.0f}..{max_m:.0f} m, step {quantum*100:.2f} cm)")

    t1 = time.time()
    print("[3/7] Baking surface normals + 12-direction horizon AO (core & outer)...")
    core_ao_steps = [1, 2, 3, 5, 7, 10, 14, 20, 28, 38, 52, 70, 96]
    # Outer spacing is 4x coarser (80 m), so scale steps to cover matching ~2.2 km horizon radius.
    outer_ao_steps = [1, 2, 3, 4, 6, 9, 13, 19, 28]
    core_normal_ao = compute_normals_and_ao(core_dem_q, CORE_EXTENT_M / (HEIGHT_SIZE - 1), core_ao_steps)
    outer_normal_ao = compute_normals_and_ao(outer_dem_q, OUTER_EXTENT_M / (HEIGHT_SIZE - 1), outer_ao_steps)
    print(
        f"      Core mean AO {core_normal_ao[:,:,2].mean():.1f}/255, "
        f"Outer mean AO {outer_normal_ao[:,:,2].mean():.1f}/255 ({time.time() - t1:.1f}s)"
    )

    t2 = time.time()
    print("[4/7] Fetching USGS National Map 4096x4096 satellite orthophotography (core & outer)...")
    core_raw_rgb = fetch_imagery_grid(
        CORE_XMIN, CORE_YMIN, CORE_EXTENT_M, ALBEDO_SIZE, DEFAULT_SR, "core", tiles=4, cache_dir=args.cache
    )
    outer_raw_rgb = fetch_imagery_grid(
        OUTER_XMIN, OUTER_YMIN, OUTER_EXTENT_M, ALBEDO_SIZE, DEFAULT_SR, "outer", tiles=4, cache_dir=args.cache
    )
    print(f"      Fetched core + outer 4096^2 RGB in {time.time() - t2:.1f}s")

    if args.preview is not None:
        args.preview.mkdir(parents=True, exist_ok=True)
        Image.fromarray(outer_raw_rgb, mode="RGB").resize(
            (1024, 1024), Image.Resampling.BILINEAR
        ).save(args.preview / "outer_raw.png")
        Image.fromarray(outer_raw_rgb[0:1400, 2696:4096], mode="RGB").resize(
            (700, 700), Image.Resampling.BILINEAR
        ).save(args.preview / "outer_ne_before.png")

    outer_raw_rgb = match_nevada_border_color(outer_raw_rgb)
    if args.preview is not None:
        Image.fromarray(outer_raw_rgb[0:1400, 2696:4096], mode="RGB").resize(
            (700, 700), Image.Resampling.BILINEAR
        ).save(args.preview / "outer_ne_after.png")

    t3 = time.time()
    print("[5/7] Grading outer & core albedo, blending core edge, painting airbase...")
    outer_albedo, outer_lu, plain_f = grade_albedo_and_landuse(
        outer_raw_rgb,
        outer_dem_q,
        outer_normal_ao,
        OUTER_EXTENT_M,
        CLASSIFY_BASE_M,
        OUTER_EDGE_BLEND_M,
        raw_dem_for_classify=outer_dem_raw,
    )
    core_albedo, core_lu, _ = grade_albedo_and_landuse(
        core_raw_rgb,
        core_dem_q,
        core_normal_ao,
        CORE_EXTENT_M,
        CLASSIFY_BASE_M,
        0.0,
        distant_plain_override=plain_f,
    )
    distant_plain = tuple(int(round(float(c) * 255.0)) for c in plain_f)
    blend_core_maps_to_outer(
        core_albedo, outer_albedo, core_normal_ao, outer_normal_ao, CORE_TEX_BLEND_M
    )
    paint_airbase_on_albedo(
        core_albedo[:, :, :3],
        core_albedo[:, :, 3],
        CORE_EXTENT_M,
        AIRBASE_X_M,
        AIRBASE_Z_M,
        AIRBASE_HDG_DEG,
        AIRBASE_LEN_M,
        AIRBASE_WID_M,
    )
    # Also paint the runway onto outer_albedo so distant LOD views match core.
    paint_airbase_on_albedo(
        outer_albedo[:, :, :3],
        outer_albedo[:, :, 3],
        OUTER_EXTENT_M,
        AIRBASE_X_M,
        AIRBASE_Z_M,
        AIRBASE_HDG_DEG,
        AIRBASE_LEN_M,
        AIRBASE_WID_M,
    )
    print(f"      Graded & blended in {time.time() - t3:.1f}s; distant_plain = {distant_plain}")

    print("[6/7] Writing PNGs & terrain.ron...")
    Image.fromarray(core_normal_ao, mode="RGBA").save(out_dir / "normal_ao.png", compress_level=6)
    Image.fromarray(outer_normal_ao, mode="RGBA").save(out_dir / "outer_normal_ao.png", compress_level=6)
    Image.fromarray(core_albedo, mode="RGBA").save(out_dir / "albedo.png", compress_level=6)
    Image.fromarray(outer_albedo, mode="RGBA").save(out_dir / "outer_albedo.png", compress_level=6)
    Image.fromarray(core_lu, mode="L").save(out_dir / "landuse.png", compress_level=6)
    Image.fromarray(outer_lu, mode="L").save(out_dir / "outer_landuse.png", compress_level=6)

    existing_detail = pathlib.Path("data/terrain/sierra/detail.png")
    if args.skip_detail and existing_detail.is_file():
        (out_dir / "detail.png").write_bytes(existing_detail.read_bytes())
    else:
        detail_rgba = fetch_polyhaven_detail_pack(args.cache)
        Image.fromarray(detail_rgba, mode="RGBA").save(out_dir / "detail.png", compress_level=6)

    write_terrain_ron(
        out_dir / "terrain.ron",
        args.name,
        min_m,
        max_m,
        base_level_m,
        distant_plain,
        (AIRBASE_X_M, AIRBASE_Z_M, AIRBASE_ELEV_M, AIRBASE_HDG_DEG, AIRBASE_LEN_M, AIRBASE_WID_M),
    )

    if args.preview is not None:
        print(f"[7/7] Writing previews to {args.preview}...")
        render_shaded_preview(outer_albedo, outer_normal_ao, 1024).save(args.preview / "outer_shaded.png")
        render_shaded_preview(core_albedo, core_normal_ao, 1024).save(args.preview / "core_shaded.png")
        render_landuse_preview(outer_lu, 1024).save(args.preview / "outer_landuse.png")
        render_landuse_preview(core_lu, 1024).save(args.preview / "core_landuse.png")
    else:
        print("[7/7] Done.")

    print(f"      Total time: {time.time() - t0:.1f}s -> {out_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
