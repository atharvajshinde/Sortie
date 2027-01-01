"""Ground colour of the Himalayas from single Sentinel-2 scenes.

All nine are of 19 September 2022, one pass of the satellite with hardly a
cloud and little snow, so there are no seams. Level 2A, as cloud-optimised
GeoTIFF on the AWS open data of Element 84, no account needed. Only the parts
that are used are downloaded. Contains modified Copernicus Sentinel data 2022;
the licence of the Copernicus Sentinel data allows use, change and sharing with
that notice.
"""

from __future__ import annotations

import functools
import pathlib
import struct
import time
import zlib

import numpy as np
import requests

import fetch_nordland as fn

SCENE = (
    "https://sentinel-cogs.s3.us-west-2.amazonaws.com/sentinel-s2-l2a-cogs/43/S/"
    "{a}/2022/9/S2B_43S{a}_20220919_0_L2A/{band}.tif"
)
# West edge of each column and north edge of each row of scenes, UTM zone 43N.
COLUMNS = {"D": 399_960, "E": 499_980, "F": 600_000}
ROWS = {"U": 3_900_000, "T": 3_800_040, "S": 3_700_020}
SIDE_M = 109_800
BANDS = ("B04", "B03", "B02")
CACHE = pathlib.Path(".cache/terrain/himalayas/scene")


class Cog:
    """One band of a scene, read in ranges. `level` halves it that many times."""

    def __init__(self, url: str, name: str):
        self.url, self.name = url, name
        raw = self.part(0, 262_144, "head")
        self.levels = []
        (at,) = struct.unpack_from("<I", raw, 4)
        while at:
            (n,) = struct.unpack_from("<H", raw, at)
            tags = {}
            for k in range(n):
                tag, kind, count = struct.unpack_from("<HHI", raw, at + 2 + 12 * k)
                if kind not in (3, 4):
                    continue
                fmt = f"<{count}{'H' if kind == 3 else 'I'}"
                where = at + 10 + 12 * k
                if struct.calcsize(fmt) > 4:
                    (where,) = struct.unpack_from("<I", raw, where)
                tags[tag] = struct.unpack_from(fmt, raw, where)
            assert (tags[258][0], tags[259][0], tags[317][0]) == (16, 8, 2)
            self.levels.append((tags[256][0], tags[322][0], tags[324], tags[325]))
            (at,) = struct.unpack_from("<I", raw, at + 2 + 12 * n)

    def part(self, start: int, size: int, tag: str) -> bytes:
        """Bytes of the file, downloaded once into the cache."""
        CACHE.mkdir(parents=True, exist_ok=True)
        path = CACHE / f"{self.name}_{tag}.bin"
        if path.is_file():
            return path.read_bytes()
        head = {"Range": f"bytes={start}-{start + size - 1}", "User-Agent": "terrain-fetch/1.0"}
        last = ""
        for attempt in range(6):
            try:
                r = requests.get(self.url, headers=head, timeout=120)
                if r.status_code == 206 and len(r.content) == size:
                    tmp = path.with_name(path.name + ".tmp")
                    tmp.write_bytes(r.content)
                    tmp.replace(path)
                    return r.content
                last = f"HTTP {r.status_code}, {len(r.content)} bytes"
            except requests.RequestException as exc:
                last = str(exc)
            time.sleep(2.0 * (attempt + 1))
        raise RuntimeError(f"{path.name}: {last}")

    def window(self, level: int, x0: int, y0: int, x1: int, y1: int) -> np.ndarray:
        """Pixels of a level; 0 where the scene has nothing."""
        width, side, offsets, sizes = self.levels[level]
        across = -(-width // side)
        out = np.zeros((y1 - y0, x1 - x0), dtype=np.uint16)
        for ty in range(max(y0, 0) // side, (min(y1, width) - 1) // side + 1):
            for tx in range(max(x0, 0) // side, (min(x1, width) - 1) // side + 1):
                k = ty * across + tx
                if sizes[k] == 0:
                    continue
                raw = zlib.decompress(self.part(offsets[k], sizes[k], f"{level}_{k}"))
                tile = np.cumsum(np.frombuffer(raw, "<u2").reshape(side, side), axis=1, dtype=np.uint16)
                a, b = max(x0, tx * side), min(x1, (tx + 1) * side)
                c, d = max(y0, ty * side), min(y1, (ty + 1) * side)
                out[c - y0 : d - y0, a - x0 : b - x0] = tile[c - ty * side : d - ty * side, a - tx * side : b - tx * side]
        return out


@functools.cache
def cog(a: str, band: str) -> Cog:
    return Cog(SCENE.format(a=a, band=band), f"s2b_{a}_{band}")


def colour(west: float, north: float, side_m: float, level: int) -> np.ndarray:
    """Reflectance, red, green and blue, of a square in pixels of 10 m times
    two to the power of `level`. 0 where no scene reaches."""
    px = 10.0 * 2**level
    n = round(side_m / px)
    out = np.zeros((n, n, 3), dtype=np.float32)
    have = np.zeros((n, n), dtype=bool)
    for col, w in COLUMNS.items():
        for row, t in ROWS.items():
            x0, y0 = round((west - w) / px), round((t - north) / px)
            if x0 >= SIDE_M / px or y0 >= SIDE_M / px or x0 + n <= 0 or y0 + n <= 0:
                continue
            got = fn.parallel([lambda b=b: cog(col + row, b).window(level, x0, y0, x0 + n, y0 + n) for b in BANDS])
            rgb = np.stack(got, axis=-1)
            fresh = (rgb.min(axis=-1) > 0) & ~have
            out[fresh] = rgb[fresh] * 1e-4
            have |= fresh
    return out


def crisp(rgb: np.ndarray, much: float) -> np.ndarray:
    """Edges a little sharper, by lightness alone so that no colours appear."""
    light = rgb @ fn.LUMA
    blur = light.copy()
    for axis in (0, 1):
        blur = 0.25 * np.roll(blur, 1, axis) + 0.5 * blur + 0.25 * np.roll(blur, -1, axis)
    gain = np.clip((light + much * (light - blur)) / np.maximum(light, 1e-4), 0.6, 1.5)
    return rgb * gain[..., None]
