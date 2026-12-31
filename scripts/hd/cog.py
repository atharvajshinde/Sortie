"""Reads parts of cloud-optimised GeoTIFFs over HTTP without GDAL.

Only the tiles that are needed are asked for. Each is wrapped as a small TIFF
of its own, so that Pillow's libtiff undoes the compression and the predictor.
"""

import io
import struct
import time

import numpy as np
import requests
from PIL import Image

AGENT = {"User-Agent": "terrain-fetch/1.0"}
SESSION = requests.Session()


def get(url, headers=None, **kw):
    for attempt in range(7):
        try:
            r = SESSION.get(url, headers={**AGENT, **(headers or {})}, timeout=120, **kw)
            if r.status_code in (200, 206):
                return r.content
            if r.status_code == 404:
                raise FileNotFoundError(url)
        except requests.RequestException:
            pass
        time.sleep(2 + 4 * attempt)
    raise OSError(f"no answer from {url}")


def ranged(url, start, size):
    return get(url, {"Range": f"bytes={start}-{start + size - 1}"})


class Cog:
    """One file and its reduced copies (`levels[0]` is the full size)."""

    TYPES = {1: "B", 2: "s", 3: "H", 4: "I", 12: "d", 16: "Q"}

    def __init__(self, url):
        self.url = url
        head = ranged(url, 0, 400_000)
        if head[:2] != b"II":
            raise ValueError(f"{url}: byte order")
        self.big = struct.unpack("<H", head[2:4])[0] == 43
        self.levels = []
        at = struct.unpack("<Q", head[8:16])[0] if self.big else struct.unpack("<I", head[4:8])[0]
        while at:
            tags, at = self._directory(head, at)
            if tags.get(254, [0])[0] in (0, 1):
                self.levels.append(tags)
        t = self.levels[0]
        self.west, self.north = t[33922][3], t[33922][4]
        self.step = t[33550][0]

    def _directory(self, head, at):
        count, entry, wide = (("<Q", 20, 8) if self.big else ("<H", 12, 4))
        n = struct.unpack_from(count, head, at)[0]
        p = at + struct.calcsize(count)
        tags = {}
        for k in range(n):
            tag, kind = struct.unpack_from("<HH", head, p)
            many = struct.unpack_from("<Q" if self.big else "<I", head, p + 4)[0]
            fmt = self.TYPES.get(kind)
            place = p + 4 + wide
            if fmt and fmt != "s":
                size = struct.calcsize("<" + fmt) * many
                if size > wide:
                    place = struct.unpack_from("<Q" if self.big else "<I", head, place)[0]
                data = head if place + size <= len(head) else None
                if data is None:
                    data, place = ranged(self.url, place, size), 0
                tags[tag] = struct.unpack_from(f"<{many}{fmt}", data, place)
            p += entry
        return tags, struct.unpack_from("<Q" if self.big else "<I", head, p)[0]

    def step_of(self, level):
        """Size of a pixel of `level`, in the units of the projection."""
        return self.step * self.levels[0][256][0] / self.levels[level][256][0]

    def tile(self, level, i, j):
        """Tile (i, j) of a level as float32."""
        t = self.levels[level]
        tw, th = t[322][0], t[323][0]
        across = -(-t[256][0] // tw)
        k = j * across + i
        size = t[325][k]
        if size == 0:
            return np.full((th, tw), np.nan, np.float32)
        data = ranged(self.url, t[324][k], size)
        fields = [
            (256, 3, tw), (257, 3, th), (258, 3, t[258][0]), (259, 3, t[259][0]), (262, 3, 1),
            (273, 4, 8), (277, 3, 1), (278, 3, th), (279, 4, len(data)),
            (317, 3, t.get(317, [1])[0]), (339, 3, t.get(339, [1])[0]),
        ]
        body = struct.pack("<2sHI", b"II", 42, 8 + len(data) + len(data) % 2) + data + b"\0" * (len(data) % 2)
        body += struct.pack("<H", len(fields))
        for tag, kind, v in fields:
            body += struct.pack("<HHI", tag, kind, 1) + (struct.pack("<HH", v, 0) if kind == 3 else struct.pack("<I", v))
        body += b"\0\0\0\0"
        a = np.asarray(Image.open(io.BytesIO(body)), np.float32)
        return np.where(a < -1e4, np.nan, a)

    def window(self, level, x0, y0, x1, y1):
        """Pixels of `level` that touch a box (y counts down from the north).
        Returns them with the place of the middle of the first one, or None."""
        t = self.levels[level]
        s, tw, th = self.step_of(level), t[322][0], t[323][0]
        i0, i1 = max(int((x0 - self.west) / s), 0), min(int((x1 - self.west) / s) + 1, t[256][0])
        j0, j1 = max(int((self.north - y1) / s), 0), min(int((self.north - y0) / s) + 1, t[257][0])
        if i0 >= i1 or j0 >= j1:
            return None
        ti, tj = i0 // tw, j0 // th
        rows = [
            np.hstack([self.tile(level, i, j) for i in range(ti, (i1 - 1) // tw + 1)])
            for j in range(tj, (j1 - 1) // th + 1)
        ]
        a = np.vstack(rows)[j0 - tj * th : j1 - tj * th, i0 - ti * tw : i1 - ti * tw]
        return a, self.west + (i0 + 0.5) * s, self.north - (j0 + 0.5) * s, s


def bilinear(a, x, y):
    """Values of `a` at fractional column `x` and row `y`; NaN outside."""
    h, w = a.shape
    i, j = np.floor(x).astype(int), np.floor(y).astype(int)
    ok = (i >= 0) & (j >= 0) & (i < w - 1) & (j < h - 1)
    i, j = np.clip(i, 0, w - 2), np.clip(j, 0, h - 2)
    u, v = (x - i).astype(np.float32), (y - j).astype(np.float32)
    top = a[j, i] * (1 - u) + a[j, i + 1] * u
    low = a[j + 1, i] * (1 - u) + a[j + 1, i + 1] * u
    return np.where(ok, top * (1 - v) + low * v, np.nan).astype(np.float32)
