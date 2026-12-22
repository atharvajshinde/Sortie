#!/usr/bin/env python3
"""Offline real-world terrain fetcher and baker for Sortie (Decision D-084).

Downloads 100% Public Domain U.S. Geological Survey data for a 40.96 x 40.96 km
region in exact UTM metres (no login, no CAPTCHA):
  - Elevation: USGS 3DEP Elevation ImageServer (32-bit float GeoTIFF)
  - Satellite RGB: USGS The National Map USGSImageryOnly (NAIP / High-Res Ortho)

Default theatre: "Sierra Range" (Owens Valley & Eastern Sierra Nevada, CA —
Mt. Whitney 4,421 m, Owens Valley 1,130 m, Inyo Mountains 3,300 m, and a real
flattened 3,000 m modern military runway on the Owens Valley floor).

Outputs into --out (default data/terrain/sierra/):
  - height.png     : 2049x2049 16-bit greyscale PNG (20 m spacing)
  - albedo.png     : 4096x4096 8-bit RGBA PNG (colour-graded satellite RGB + material alpha)
  - normal_ao.png  : 2049x2049 8-bit RGBA PNG (surface normal X/Z + horizon AO)
  - landuse.png    : 4096x4096 8-bit greyscale PNG (derived land-cover classes)
  - terrain.ron    : Sortie TerrainDesc metadata including airbase runway coordinates
"""

from __future__ import annotations

import argparse
import concurrent.futures
import io
import math
import pathlib
import sys
import time
import urllib.parse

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
# 4 seamless CC0 textures from Poly Haven packed into R, G, B, A of detail.png:
#   R: rock/granite, G: grass/forest canopy, B: desert sand/gravel, A: alpine snow
DETAIL_ASSETS = {
    "rock": "aerial_rocks_02",
    "grass": "aerial_grass_rock",
    "sand": "sand_01",
    "snow": "snow_02",
}
DETAIL_SIZE = 512

# Default region: Owens Valley & Eastern Sierra Nevada (UTM Zone 11N, EPSG:26911)
# 40,960 m x 40,960 m -> 2049x2049 heights at 20 m, 4096x4096 imagery at 10 m.
DEFAULT_SR = "26911"
DEFAULT_XMIN = 376_000.0
DEFAULT_YMIN = 4_044_000.0
EXTENT_M = 40_960.0
HEIGHT_SIZE = 2049
ALBEDO_SIZE = 4096
EDGE_BLEND_M = 2200.0


def fetch_with_retry(url: str, params: dict[str, str], label: str) -> bytes:
    last_err: Exception | None = None
    for attempt in range(4):
        try:
            r = requests.get(url, params=params, timeout=60)
            if r.status_code == 200 and len(r.content) > 512:
                return r.content
            last_err = RuntimeError(f"{label}: HTTP {r.status_code} ({len(r.content)} B)")
        except Exception as exc:
            last_err = exc
        time.sleep(1.5 * (attempt + 1))
    raise RuntimeError(f"Failed to fetch {label}: {last_err}")


def fetch_dem_grid(
    xmin: float, ymin: float, extent_m: float, size: int, sr: str, tiles: int = 4
) -> np.ndarray:
    """Fetches a `size x size` float32 elevation grid (row 0 = north) via tiled 3DEP requests."""
    # Each tile covers an exact range of grid indices [i0..i1) so seams line up to the pixel.
    edges = np.linspace(0, size, tiles + 1, dtype=int)
    step = extent_m / (size - 1)
    # Pixel centers span [xmin, xmin + extent_m]; ArcGIS exportImage maps bbox edges
    # to outer pixel edges, so expand each tile bbox by half a pixel on each side.
    out = np.zeros((size, size), dtype=np.float32)

    def fetch_tile(tx: int, ty: int) -> tuple[int, int, int, int, np.ndarray]:
        ix0, ix1 = int(edges[tx]), int(edges[tx + 1])
        iy0, iy1 = int(edges[ty]), int(edges[ty + 1])
        tw, th = ix1 - ix0, iy1 - iy0
        # iy=0 is north (ymax), iy=size-1 is south (ymin)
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
        raw = fetch_with_retry(DEM_ENDPOINT, params, f"3DEP tile ({tx},{ty})")
        arr = np.array(Image.open(io.BytesIO(raw)), dtype=np.float32)
        if arr.shape != (th, tw):
            arr = np.array(
                Image.fromarray(arr).resize((tw, th), Image.Resampling.BILINEAR),
                dtype=np.float32,
            )
        return ix0, ix1, iy0, iy1, arr

    with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
        futs = [
            pool.submit(fetch_tile, tx, ty)
            for ty in range(tiles)
            for tx in range(tiles)
        ]
        for fut in concurrent.futures.as_completed(futs):
            ix0, ix1, iy0, iy1, arr = fut.result()
            out[iy0:iy1, ix0:ix1] = arr

    # Replace any NaN/nodata with finite neighbour median.
    bad = ~np.isfinite(out) | (out < -500.0) | (out > 9000.0)
    if np.any(bad):
        fill = float(np.median(out[~bad]))
        out[bad] = fill
    return out


def fetch_imagery_grid(
    xmin: float, ymin: float, extent_m: float, size: int, sr: str, tiles: int = 4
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
        raw = fetch_with_retry(IMAGERY_ENDPOINT, params, f"USGSImagery tile ({tx},{ty})")
        im = Image.open(io.BytesIO(raw)).convert("RGB")
        if im.size != (tw, th):
            im = im.resize((tw, th), Image.Resampling.BILINEAR)
        return ix0, ix1, iy0, iy1, np.array(im, dtype=np.uint8)

    with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
        futs = [
            pool.submit(fetch_tile, tx, ty)
            for ty in range(tiles)
            for tx in range(tiles)
        ]
        for fut in concurrent.futures.as_completed(futs):
            ix0, ix1, iy0, iy1, arr = fut.result()
            out[iy0:iy1, ix0:ix1, :] = arr
    return out


def smoothstep(edge0: float, edge1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - edge0) / max(edge1 - edge0, 1e-6), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def find_flat_airbase_site(dem: np.ndarray, extent_m: float) -> tuple[float, float, float]:
    """Finds a naturally flat low-elevation valley floor site for a 3,000 m runway."""
    n = dem.shape[0]
    step = extent_m / (n - 1)
    # Search in the central Owens Valley band (east of the Sierra wall, west of Inyo).
    # In our bbox, Owens Valley runs roughly x in [0.42..0.72]*W, y in [0.22..0.75]*H.
    gy, gx = np.gradient(dem, step)
    slope = np.hypot(gx, gy)
    best_score = 1e30
    best_ij = (n // 2, n // 2)
    half_win = int(1600.0 / step)
    for j in range(int(n * 0.25), int(n * 0.72), 16):
        for i in range(int(n * 0.42), int(n * 0.75), 16):
            patch_h = dem[j - half_win : j + half_win, i - half_win : i + half_win]
            patch_s = slope[j - half_win : j + half_win, i - half_win : i + half_win]
            # Prefer low elevation + ultra-flat floor
            score = float(np.std(patch_h)) * 12.0 + float(np.mean(patch_s)) * 500.0 + float(np.mean(patch_h)) * 0.05
            if score < best_score:
                best_score = score
                best_ij = (i, j)
    bi, bj = best_ij
    wx = -extent_m * 0.5 + bi * step
    wz = -extent_m * 0.5 + bj * step
    elev = float(np.median(dem[bj - 20 : bj + 20, bi - 20 : bi + 20]))
    return wx, wz, elev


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
    # Heading 0 = North (-Z), 90 = East (+X)
    fx, fz = math.sin(rad), -math.cos(rad)
    rx, rz = math.cos(rad), math.sin(rad)
    dx, dz = xx - cx, zz - cz
    along = dx * fx + dz * fz
    across = dx * rx + dz * rz

    # Flat inner rectangle: runway + parallel taxiway/apron (+180 m to east)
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
    # Only process the bounding box around the airbase for speed.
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

    # Graded gravel/compacted clearway pad
    pad = (np.abs(along) <= length_m * 0.5 + 140.0) & (across >= -width_m * 0.5 - 50.0) & (across <= width_m * 0.5 + 230.0)
    sub_rgb[pad] = sub_rgb[pad] * 0.55 + np.array([118.0, 112.0, 102.0]) * 0.45
    sub_a[pad] = 128

    # Parallel concrete taxiway (east side, 120 m off centerline) + connectors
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

    # Main dark asphalt fighter runway (3,000 m x 54 m = ~5.4 clean texels wide)
    # Use smooth anti-aliased masks at 10 m texel scale to avoid sub-texel stippling.
    rwy_w = max(width_m, 54.0)
    rwy_along = 1.0 - smoothstep(length_m * 0.5 - 8.0, length_m * 0.5 + 8.0, np.abs(along))
    rwy_across = 1.0 - smoothstep(rwy_w * 0.5 - 6.0, rwy_w * 0.5 + 6.0, np.abs(across))
    rwy_mask = rwy_along * rwy_across
    asphalt = np.array([54.0, 56.0, 60.0], dtype=np.float32)
    sub_rgb = sub_rgb * (1.0 - rwy_mask[:, :, None]) + asphalt * rwy_mask[:, :, None]

    # Subtle weathered concrete shoulders + touchdown zone darkening
    tdz = (
        (np.abs(np.abs(along) - (length_m * 0.5 - 380.0)) <= 180.0)
        & (np.abs(across) <= 14.0)
        & (rwy_mask > 0.5)
    )
    sub_rgb[tdz] = sub_rgb[tdz] * 0.78

    # Clean, non-aliasing threshold pads & subtle centerline strip (sized for 10 m texels)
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


def compute_normals_and_ao(dem: np.ndarray, spacing_m: float) -> np.ndarray:
    """Computes smooth surface normals (R=nx, G=nz) and multi-direction horizon AO (B)."""
    h, w = dem.shape
    # Smooth central-difference normals (matching Heightfield::smooth_normal_at_sample)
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

    # Vectorized 12-direction horizon-angle AO with 14 log-spaced steps up to 96 cells (~1.9 km)
    n_dirs = 12
    steps = [1, 2, 3, 5, 7, 10, 14, 20, 28, 38, 52, 70, 96]
    visible = np.zeros_like(dem, dtype=np.float32)
    ys = np.arange(h, dtype=np.float32)
    xs = np.arange(w, dtype=np.float32)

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
            # Clamped shifted view
            sy = np.clip(ys.astype(np.int32) + oy, 0, h - 1)
            sx = np.clip(xs.astype(np.int32) + ox, 0, w - 1)
            dh = dem[np.ix_(sy, sx)] - dem
            sin_t = dh / np.sqrt(dh * dh + dist * dist)
            np.maximum(max_sin, sin_t, out=max_sin)
        visible += 1.0 - max_sin * max_sin

    ao = np.clip(visible / n_dirs, 0.0, 1.0)
    # Slightly strengthen ridge/canyon contrast for crisp mountain legibility
    ao = np.power(ao, 1.15)

    out = np.empty((h, w, 4), dtype=np.uint8)
    out[:, :, 0] = np.clip(np.round((nx * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    out[:, :, 1] = np.clip(np.round((nz * 0.5 + 0.5) * 255.0), 0, 255).astype(np.uint8)
    out[:, :, 2] = np.clip(np.round(ao * 255.0), 0, 255).astype(np.uint8)
    out[:, :, 3] = 255
    return out


def grade_albedo_and_landuse(
    rgb: np.ndarray,
    dem: np.ndarray,
    normal_ao: np.ndarray,
    extent_m: float,
    base_level_m: float,
) -> tuple[np.ndarray, np.ndarray, tuple[int, int, int]]:
    """Grades raw satellite RGB to Sortie's art-bible albedo, builds material alpha and landuse."""
    n = rgb.shape[0]
    # Upsample DEM & slope to albedo resolution (4096) for material classification
    dem_hi = np.array(
        Image.fromarray(dem).resize((n, n), Image.Resampling.BILINEAR), dtype=np.float32
    )
    nx = (normal_ao[:, :, 0].astype(np.float32) / 255.0) * 2.0 - 1.0
    nz = (normal_ao[:, :, 1].astype(np.float32) / 255.0) * 2.0 - 1.0
    ny = np.sqrt(np.clip(1.0 - nx * nx - nz * nz, 0.0, 1.0))
    ny_hi = np.array(
        Image.fromarray(ny).resize((n, n), Image.Resampling.BILINEAR), dtype=np.float32
    )
    slope = 1.0 - ny_hi  # 0 = flat, > 0.12 (~28 deg) = steep granite slope

    # Work in float 0..1 sRGB
    col = rgb.astype(np.float32) / 255.0
    r, g, b = col[:, :, 0], col[:, :, 1], col[:, :, 2]
    luma = 0.2126 * r + 0.7152 * g + 0.0722 * b

    ao_hi = np.array(
        Image.fromarray(normal_ao[:, :, 2]).resize((n, n), Image.Resampling.BILINEAR),
        dtype=np.float32,
    ) / 255.0

    # Spectral + terrain classification:
    # 1. Water: flat valley rivers/lakes (Owens River, Diaz Lake) or true sunlit blue
    #    alpine tarns — never dark shadowed mountain rock (which has low AO).
    valley_water = (
        (dem_hi < base_level_m + 180.0)
        & (ny_hi > 0.992)
        & (luma < 0.28)
        & (b >= r * 0.96)
        & (g < 0.34)
    )
    alpine_tarn = (
        (dem_hi >= base_level_m + 180.0)
        & (ny_hi > 0.997)
        & (ao_hi > 0.78)
        & (luma < 0.20)
        & (b > r + 0.04)
        & (b > g + 0.01)
    )
    is_water = valley_water | alpine_tarn
    # 2. Snow / glacier: bright cool high-altitude (> 2,900 m)
    is_snow = (dem_hi > 2850.0) & (luma > 0.62) & (np.abs(r - b) < 0.14)
    # 3. Forest canopy: dark greenish vegetation (conifers in Sierra slopes & valley trees)
    is_forest = (
        (~is_water)
        & (~is_snow)
        & (g > r * 1.01)
        & (g > b * 1.03)
        & (luma < 0.42)
    )
    # 4. Bare rock / alpine granite: steep slopes or high rocky peaks
    is_rock = (~is_water) & (~is_snow) & (~is_forest) & ((slope > 0.09) | (dem_hi > 2650.0))

    # Colour-grade satellite imagery into clean albedo (lift baked satellite shadows
    # slightly so dynamic sun + horizon AO do the shading without crushing valleys).
    # Mild de-shadowing in linear light + crisp modern daylight saturation/contrast
    lin = np.power(np.clip(col, 0.0, 1.0), 2.2)
    # Compensate ~18% of baked topographic shadow so real-time directional sun shines cleanly
    lift = 1.0 + 0.18 * (1.0 - ao_hi[:, :, None])
    lin = lin * lift
    # Gentle natural saturation boost (+14%) so ochre hills, deep river greens & alpine peaks sing
    luma_lin = (
        0.2126 * lin[:, :, 0] + 0.7152 * lin[:, :, 1] + 0.0722 * lin[:, :, 2]
    )[:, :, None]
    lin = luma_lin + (lin - luma_lin) * 1.14
    lin = np.clip(lin * 0.94 + 0.0015, 0.0, 0.92)
    # Deepen water tint slightly so fresnel sky reflection pops cleanly
    water_rgb = np.array([0.020, 0.048, 0.064], dtype=np.float32)
    lin[is_water] = lin[is_water] * 0.30 + water_rgb * 0.70

    graded_srgb = np.power(np.clip(lin, 0.0, 1.0), 1.0 / 2.2)

    # Compute mean edge colour for seamless distant_plain blending
    border_pixels = np.concatenate(
        [
            graded_srgb[:32, :, :].reshape(-1, 3),
            graded_srgb[-32:, :, :].reshape(-1, 3),
            graded_srgb[:, :32, :].reshape(-1, 3),
            graded_srgb[:, -32:, :].reshape(-1, 3),
        ],
        axis=0,
    )
    # Weight towards Owens Valley floor tones so the horizon plain looks natural
    valley_mask = (dem_hi < base_level_m + 350.0) & (~is_water)
    if np.any(valley_mask):
        plain_f = np.median(graded_srgb[valley_mask], axis=0)
    else:
        plain_f = np.median(border_pixels, axis=0)
    distant_plain = tuple(int(round(c * 255.0)) for c in plain_f)

    # Blend outer EDGE_BLEND_M band smoothly into distant_plain
    texel = extent_m / n
    coords = (np.arange(n, dtype=np.float32) + 0.5) * texel
    dist_edge = np.minimum(
        np.minimum(coords, extent_m - coords)[None, :],
        np.minimum(coords, extent_m - coords)[:, None],
    )
    edge_t = smoothstep(0.0, EDGE_BLEND_M, dist_edge)
    graded_srgb = plain_f[None, None, :] * (1.0 - edge_t[:, :, None]) + graded_srgb * edge_t[:, :, None]

    # Material channel stored in albedo alpha:
    #   0   = water
    #   64  = bare rock / scree
    #   128 = open valley / scrub / desert
    #   200 = alpine snow
    #   255 = forest canopy
    alpha = np.full((n, n), 128, dtype=np.float32)
    alpha[is_rock] = 64.0
    alpha[is_snow] = 200.0
    alpha[is_forest] = 255.0
    alpha[is_water] = 0.0
    # Fade material to open ground at map border
    alpha = 128.0 + (alpha - 128.0) * edge_t

    albedo_rgba = np.empty((n, n, 4), dtype=np.uint8)
    albedo_rgba[:, :, :3] = np.clip(np.round(graded_srgb * 255.0), 0, 255).astype(np.uint8)
    albedo_rgba[:, :, 3] = np.clip(np.round(alpha), 0, 255).astype(np.uint8)

    # LandUse encoding: low 4 bits = LandUse class (matches sortie_terrain::landuse::LandUse)
    # Pasture=0, Scrub=10, Rock=11, Conifer=9, Water=15, Village=13
    lu = np.full((n, n), 10, dtype=np.uint8)  # Scrub / open arid valley
    lu[is_rock | is_snow] = 11  # Rock / alpine
    lu[is_forest] = 9  # Conifer
    lu[is_water] = 15  # Water

    return albedo_rgba, lu, distant_plain


def fetch_polyhaven_detail_pack() -> np.ndarray:
    """Downloads 4 Poly Haven CC0 1k diffuse textures and packs high-contrast
    zero-mean luminance channels into a 512x512 RGBA tiling detail map."""
    out = np.full((DETAIL_SIZE, DETAIL_SIZE, 4), 128, dtype=np.uint8)
    order = ["rock", "grass", "sand", "snow"]
    for ch, key in enumerate(order):
        asset = DETAIL_ASSETS[key]
        meta = requests.get(POLYHAVEN_FILES_API.format(asset=asset), timeout=30).json()
        diff = meta["Diffuse"]["1k"]
        fmt = "jpg" if "jpg" in diff else "png"
        url = diff[fmt]["url"]
        print(f"      Detail [{key}] <- {url}")
        raw = fetch_with_retry(url, {}, f"PolyHaven {asset}")
        im = Image.open(io.BytesIO(raw)).convert("L").resize(
            (DETAIL_SIZE, DETAIL_SIZE), Image.Resampling.LANCZOS
        )
        lum = np.array(im, dtype=np.float32) / 255.0
        # Zero-mean normalise so detail modulates satellite albedo without colour shift.
        centered = (lum - float(lum.mean())) / max(float(lum.std()) * 2.6, 0.08)
        out[:, :, ch] = np.clip(np.round((0.5 + 0.5 * np.tanh(centered)) * 255.0), 0, 255).astype(
            np.uint8
        )
    return out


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
    provenance: "Real-world U.S. Geological Survey 3DEP Elevation & USGS The National Map Imagery (Owens Valley & Eastern Sierra Nevada, CA; UTM 11N EPSG:26911 376000..416960 E, 4044000..4084960 N). U.S. Federal Public Domain (17 U.S.C. 105). Baked offline by scripts/fetch_terrain.py.",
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
    base_level_m: {base_level_m:.1f},
    edge_blend_m: {EDGE_BLEND_M:.1f},
    free_flight: FreeFlightStart(
        x_m: 11800.0,
        altitude_m: 2250.0,
        z_m: 10600.0,
        heading_deg: 302.0,
        speed_mps: 230.0,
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
    parser = argparse.ArgumentParser(description="Fetch and bake real-world USGS terrain for Sortie.")
    parser.add_argument("--out", type=pathlib.Path, default=pathlib.Path("data/terrain/sierra"))
    parser.add_argument("--name", default="Sierra Range")
    args = parser.parse_args()

    out_dir: pathlib.Path = args.out
    out_dir.mkdir(parents=True, exist_ok=True)

    t0 = time.time()
    print(f"[1/5] Fetching USGS 3DEP 2049x2049 elevation (40.96 km Owens Valley / Eastern Sierra)...")
    dem = fetch_dem_grid(DEFAULT_XMIN, DEFAULT_YMIN, EXTENT_M, HEIGHT_SIZE, DEFAULT_SR, tiles=4)
    print(f"      DEM range: {dem.min():.1f} m .. {dem.max():.1f} m ({time.time() - t0:.1f}s)")

    # Base level matches the Owens Valley floor (~20th percentile) so outer edges blend seamlessly.
    base_level_m = float(round(np.percentile(dem, 18) / 10.0) * 10.0)
    print(f"[2/5] Blending outer {EDGE_BLEND_M:.0f} m border to base level {base_level_m:.0f} m & flattening airbase...")
    coords = np.linspace(0.0, EXTENT_M, HEIGHT_SIZE, dtype=np.float32)
    edge_dist = np.minimum(
        np.minimum(coords, EXTENT_M - coords)[None, :],
        np.minimum(coords, EXTENT_M - coords)[:, None],
    )
    edge_blend = smoothstep(0.0, EDGE_BLEND_M, edge_dist)
    dem = (base_level_m * (1.0 - edge_blend) + dem * edge_blend).astype(np.float32)

    # Locate naturally flat Owens Valley site and flatten a 3,000 m x 45 m fighter runway (RWY 16/34)
    ab_x, ab_z, ab_elev = find_flat_airbase_site(dem, EXTENT_M)
    ab_hdg, ab_len, ab_wid = 340.0, 3000.0, 45.0
    dem = flatten_runway_in_dem(dem, EXTENT_M, ab_x, ab_z, ab_elev, ab_hdg, ab_len, ab_wid)
    print(f"      Airbase RWY 16/34 at world ({ab_x:.0f}, {ab_z:.0f}), elev {ab_elev:.1f} m")

    min_m = float(math.floor((dem.min() - 20.0) / 10.0) * 10.0)
    max_m = float(math.ceil((dem.max() + 20.0) / 10.0) * 10.0)
    q = np.clip(np.round((dem - min_m) / (max_m - min_m) * 65535.0), 0, 65535).astype(np.uint16)
    Image.frombytes("I;16", (HEIGHT_SIZE, HEIGHT_SIZE), q.tobytes()).save(
        out_dir / "height.png", compress_level=6
    )
    print(f"      Wrote height.png ({HEIGHT_SIZE}x{HEIGHT_SIZE}, {min_m:.0f}..{max_m:.0f} m, step {(max_m-min_m)/65535*100:.2f} cm)")

    t1 = time.time()
    print(f"[3/5] Baking 2049x2049 surface normals + 12-direction horizon AO...")
    normal_ao = compute_normals_and_ao(dem, EXTENT_M / (HEIGHT_SIZE - 1))
    Image.fromarray(normal_ao, mode="RGBA").save(out_dir / "normal_ao.png", compress_level=6)
    print(f"      Wrote normal_ao.png (mean AO {normal_ao[:,:,2].mean():.1f}/255, {time.time() - t1:.1f}s)")

    t2 = time.time()
    print(f"[4/5] Fetching USGS National Map 4096x4096 satellite orthophotography...")
    raw_rgb = fetch_imagery_grid(DEFAULT_XMIN, DEFAULT_YMIN, EXTENT_M, ALBEDO_SIZE, DEFAULT_SR, tiles=4)
    print(f"      Fetched 4096x4096 RGB in {time.time() - t2:.1f}s")

    t3 = time.time()
    print(f"[5/5] Grading satellite albedo, painting airbase runway, writing landuse & terrain.ron...")
    albedo_rgba, landuse, distant_plain = grade_albedo_and_landuse(
        raw_rgb, dem, normal_ao, EXTENT_M, base_level_m
    )
    paint_airbase_on_albedo(
        albedo_rgba[:, :, :3],
        albedo_rgba[:, :, 3],
        EXTENT_M,
        ab_x,
        ab_z,
        ab_hdg,
        ab_len,
        ab_wid,
    )
    Image.fromarray(albedo_rgba, mode="RGBA").save(out_dir / "albedo.png", compress_level=6)
    Image.fromarray(landuse, mode="L").save(out_dir / "landuse.png", compress_level=6)
    detail_rgba = fetch_polyhaven_detail_pack()
    Image.fromarray(detail_rgba, mode="RGBA").save(out_dir / "detail.png", compress_level=6)
    write_terrain_ron(
        out_dir / "terrain.ron",
        args.name,
        min_m,
        max_m,
        base_level_m,
        distant_plain,
        (ab_x, ab_z, ab_elev, ab_hdg, ab_len, ab_wid),
    )
    print(f"      Done in {time.time() - t0:.1f}s total! Output in {out_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
