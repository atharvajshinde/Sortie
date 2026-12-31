"""Small modelling, UV-packing and texture-baking kit for scripted cockpits.

Parts are built from a few primitives (chamfered box, lathe, loft, grid,
extrusion) in millimetres, in a panel frame: +x right, +y up along the panel,
+z out of the panel towards the pilot. Each primitive writes its own UV charts
in millimetres, so nothing depends on automatic unwrapping, and repeated parts
(screws, switches, keys) share one set of charts.

`Builder` collects placed parts per glTF node, packs the charts into atlases,
bakes them in Cycles and creates the final Blender objects.
"""

from __future__ import annotations

import math
from typing import Callable, Dict, List, Optional, Sequence, Tuple

import bpy
import numpy as np
from mathutils import Matrix
from mathutils.geometry import tessellate_polygon
from PIL import Image, ImageDraw, ImageFilter, ImageFont

MM = 0.001
NO_DECAL = (0.0, 0.0)


# --------------------------------------------------------------------------
# Matrices (numpy 4x4, column vectors)
# --------------------------------------------------------------------------
def translate(x: float, y: float, z: float) -> np.ndarray:
    m = np.eye(4)
    m[:3, 3] = (x, y, z)
    return m


def rotate(axis: str, deg: float) -> np.ndarray:
    return np.array(Matrix.Rotation(math.radians(deg), 4, axis.upper()))


def scale(s: float) -> np.ndarray:
    return np.diag([s, s, s, 1.0])


def frame(origin, right, up) -> np.ndarray:
    """Frame whose x is `right`, y is `up` (made orthogonal) and z the normal."""
    r = np.array(right, float)
    r /= np.linalg.norm(r)
    n = np.cross(r, np.array(up, float))
    n /= np.linalg.norm(n)
    m = np.eye(4)
    m[:3, 0], m[:3, 1], m[:3, 2], m[:3, 3] = r, np.cross(n, r), n, origin
    return m


# --------------------------------------------------------------------------
# Part: a triangle soup with charts, material ids and decal coordinates
# --------------------------------------------------------------------------
class Part:
    def __init__(self, smooth_deg: float = 40.0):
        self.smooth_deg = smooth_deg
        self.p: List[np.ndarray] = []
        self.uv: List[np.ndarray] = []
        self.chart: List[int] = []
        self.mat: List[str] = []
        self.charts = 0

    def new_chart(self) -> int:
        self.charts += 1
        return self.charts - 1

    def tri(self, pts, uvs, chart: int, mat: str) -> None:
        a = np.array(pts, float)
        if np.linalg.norm(np.cross(a[1] - a[0], a[2] - a[0])) < 1e-9:
            return
        self.p.append(a)
        self.uv.append(np.array(uvs, float))
        self.chart.append(chart)
        self.mat.append(mat)

    def merge(self, other: "Part", m: Optional[np.ndarray] = None) -> "Part":
        for p, uv, c, mt in zip(other.p, other.uv, other.chart, other.mat):
            q = p if m is None else p @ m[:3, :3].T + m[:3, 3]
            self.p.append(q)
            self.uv.append(uv)
            self.chart.append(c + self.charts)
            self.mat.append(mt)
        self.charts += other.charts
        return self

    def moved(self, x=0.0, y=0.0, z=0.0) -> "Part":
        return self.xform(translate(x, y, z))

    def xform(self, m: np.ndarray) -> "Part":
        self.p = [p @ m[:3, :3].T + m[:3, 3] for p in self.p]
        return self

    def outward(self) -> "Part":
        """Flips the winding of a (nearly) closed solid if it is inside out."""
        c = np.mean(np.concatenate(self.p), axis=0)
        vol = sum(float(np.dot(np.cross(p[1] - p[0], p[2] - p[0]), p.mean(0) - c)) for p in self.p)
        return self.flip() if vol < 0 else self

    def facing(self, point) -> "Part":
        """Flips an open surface so that it faces `point`."""
        q = np.array(point, float)
        s = sum(float(np.dot(np.cross(p[1] - p[0], p[2] - p[0]), q - p.mean(0))) for p in self.p)
        return self.flip() if s < 0 else self

    def flip(self) -> "Part":
        self.p = [p[::-1].copy() for p in self.p]
        self.uv = [u[::-1].copy() for u in self.uv]
        return self

    def normals(self) -> np.ndarray:
        """Area-weighted corner normals, smoothed below `smooth_deg`."""
        p = np.array(self.p)
        fn = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
        unit = fn / np.maximum(np.linalg.norm(fn, axis=1, keepdims=True), 1e-12)
        groups: Dict[Tuple[int, int, int], List[int]] = {}
        keys = np.round(p * 200.0).astype(int)
        for t in range(len(p)):
            for k in range(3):
                groups.setdefault(tuple(keys[t, k]), []).append(t)
        lim = math.cos(math.radians(self.smooth_deg))
        out = np.zeros_like(p)
        for t in range(len(p)):
            for k in range(3):
                idx = groups[tuple(keys[t, k])]
                near = unit[idx] @ unit[t] > lim
                n = fn[idx][near].sum(0)
                out[t, k] = n / max(np.linalg.norm(n), 1e-12)
        return out


# --------------------------------------------------------------------------
# Primitives
# --------------------------------------------------------------------------
def grid(points, mat: str, part: Optional[Part] = None, smooth_deg: float = 40.0) -> Part:
    """Surface through a (rows, cols, 3) array, unwrapped by arc length."""
    pts = np.array(points, float)
    part = part or Part(smooth_deg)
    ch = part.new_chart()
    du = np.linalg.norm(np.diff(pts, axis=1), axis=2).mean(0)
    dv = np.linalg.norm(np.diff(pts, axis=0), axis=2).mean(1)
    u = np.concatenate([[0.0], np.cumsum(du)])
    v = np.concatenate([[0.0], np.cumsum(dv)])
    for i in range(pts.shape[0] - 1):
        for j in range(pts.shape[1] - 1):
            a, b, c, d = pts[i, j], pts[i, j + 1], pts[i + 1, j + 1], pts[i + 1, j]
            ua, ub, uc, ud = (u[j], v[i]), (u[j + 1], v[i]), (u[j + 1], v[i + 1]), (u[j], v[i + 1])
            part.tri((a, b, c), (ua, ub, uc), ch, mat)
            part.tri((a, c, d), (ua, uc, ud), ch, mat)
    return part


def polygon(poly, z: float, mat: str, part: Optional[Part] = None) -> Part:
    """Flat polygon in the xy plane (any simple outline)."""
    part = part or Part()
    ch = part.new_chart()
    q = [(float(x), float(y), 0.0) for x, y in poly]
    for tri in tessellate_polygon([q]):
        ps = [(q[i][0], q[i][1], z) for i in tri]
        n = np.cross(np.subtract(ps[1], ps[0]), np.subtract(ps[2], ps[0]))
        if n[2] < 0:
            ps = ps[::-1]
        part.tri(ps, [(a[0], a[1]) for a in ps], ch, mat)
    return part


def extrude(poly, depth: float, mat: str, chamfer: float = 0.0, smooth_deg: float = 30.0) -> Part:
    """Outline raised from z=0 to `depth`; no back face (it is never seen)."""
    part = Part(smooth_deg)
    p = np.array(poly, float)
    area = 0.5 * np.sum(p[:, 0] * np.roll(p[:, 1], -1) - np.roll(p[:, 0], -1) * p[:, 1])
    if area < 0:
        p = p[::-1]
    n = len(p)
    if chamfer > 0:
        inner = []
        for i in range(n):
            e0 = p[i] - p[i - 1]
            e1 = p[(i + 1) % n] - p[i]
            n0 = np.array([-e0[1], e0[0]]) / max(np.linalg.norm(e0), 1e-9)
            n1 = np.array([-e1[1], e1[0]]) / max(np.linalg.norm(e1), 1e-9)
            m = n0 + n1
            inner.append(p[i] + m * chamfer / max(1.0 + float(n0 @ n1), 0.3))
        inner = np.array(inner)
    else:
        inner = p
    polygon(inner, depth, mat, part)
    for i in range(n):
        j = (i + 1) % n
        a, b = p[i], p[j]
        rows = [[(*a, 0.0), (*b, 0.0)], [(*a, depth - chamfer), (*b, depth - chamfer)]]
        if chamfer > 0:
            rows.append([(*inner[i], depth), (*inner[j], depth)])
        grid(rows, mat, part)
    return part


def cover(profile, w: float, wall: float, mat: str, chamfer: float = 0.0) -> Tuple[Part, Part]:
    """Hollow cap, open below, as its outside and its inside. `profile` is the
    side view as (y, z), convex, its first edge being the open one."""
    q = np.array(profile, float)

    def side_by_side(pts, half, bevel):
        """Both halves of a solid across x, without the face of the first edge."""
        out = Part(30.0)
        solid = extrude(pts, half, mat, bevel)
        a, along = pts[0], pts[1] - pts[0]
        keep = [i for i, p in enumerate(solid.p)
                if not all(abs(along[0] * (v[1] - a[1]) - along[1] * (v[0] - a[0])) < 1e-6 for v in p)]
        for name in ("p", "uv", "chart", "mat"):
            setattr(solid, name, [getattr(solid, name)[i] for i in keep])
        # The outline's (y, z) become the part's, and its depth points along +x.
        turn = np.eye(4)
        turn[:3, :3] = ((0, 0, 1), (1, 0, 0), (0, 1, 0))
        out.merge(solid, turn)
        mirror = Part().merge(out).xform(np.diag([-1.0, 1.0, 1.0, 1.0])).flip()
        return out.merge(mirror)

    middle = q.mean(0)
    inner = middle + (q - middle) * (1.0 - 2.0 * wall / (q.max(0) - q.min(0)))
    inner[:2, 1] = q[0, 1]
    outside = side_by_side(q, w / 2, chamfer)
    # Rim between the two shells.
    x0, x1, (y0, z), (y1, _) = w / 2 - chamfer, w / 2 - wall, q[0], q[1]
    ring = [[(sx * x, y, z) for sx, y in ((-1, a), (1, a), (1, b), (-1, b), (-1, a))]
            for x, a, b in ((x0, y0, y1), (x1, inner[0, 0], inner[1, 0]))]
    grid(ring, mat, outside)
    for t in range(len(outside.p) - 8, len(outside.p)):
        p = outside.p[t]
        if np.cross(p[1] - p[0], p[2] - p[0])[2] > 0:
            outside.p[t], outside.uv[t] = p[::-1].copy(), outside.uv[t][::-1].copy()
    return outside, side_by_side(inner, w / 2 - wall, 0.0).flip()


def rect(w: float, h: float, cx: float = 0.0, cy: float = 0.0):
    return [(cx - w / 2, cy - h / 2), (cx + w / 2, cy - h / 2), (cx + w / 2, cy + h / 2), (cx - w / 2, cy + h / 2)]


def round_rect(w: float, h: float, r: float, n: int = 3, cx: float = 0.0, cy: float = 0.0):
    out = []
    for qx, qy, a0 in ((1, 1, 0), (-1, 1, 90), (-1, -1, 180), (1, -1, 270)):
        for i in range(n + 1):
            a = math.radians(a0 + 90.0 * i / n)
            out.append((cx + qx * (w / 2 - r) + r * math.cos(a), cy + qy * (h / 2 - r) + r * math.sin(a)))
    return out


def box(w: float, h: float, d: float, mat: str, chamfer: float = 0.0) -> Part:
    return extrude(rect(w, h), d, mat, chamfer)


def lathe(profile, segs: int, mat, smooth_deg: float = 40.0, flutes: float = 0.0) -> Part:
    """Revolves (radius, z) points about z. `mat` is a name or one per segment.
    `flutes` pulls every other radius in by that fraction (grip knobs)."""
    part = Part(smooth_deg)
    ang = np.linspace(0.0, 2.0 * math.pi, segs + 1)
    wob = np.where(np.arange(segs + 1) % 2 == 1, 1.0 - flutes, 1.0)
    for i in range(len(profile) - 1):
        (r0, z0), (r1, z1) = profile[i], profile[i + 1]
        m = mat if isinstance(mat, str) else mat[i]
        ring0 = np.stack([r0 * wob * np.cos(ang), r0 * wob * np.sin(ang), np.full(segs + 1, z0)], 1)
        ring1 = np.stack([r1 * wob * np.cos(ang), r1 * wob * np.sin(ang), np.full(segs + 1, z1)], 1)
        if abs(z1 - z0) < 0.5 * abs(r1 - r0):
            ch = part.new_chart()
            for s in range(segs):
                a, b, c, d = ring0[s], ring0[s + 1], ring1[s + 1], ring1[s]
                part.tri((a, b, c), [q[:2] for q in (a, b, c)], ch, m)
                part.tri((a, c, d), [q[:2] for q in (a, c, d)], ch, m)
        else:
            grid(np.stack([ring0, ring1]), m, part)
    return part.outward()


def superellipse(rx: float, ry: float, n: int, power: float = 2.4):
    out = []
    for i in range(n + 1):
        a = 2.0 * math.pi * i / n
        c, s = math.cos(a), math.sin(a)
        out.append((rx * math.copysign(abs(c) ** (2 / power), c), ry * math.copysign(abs(s) ** (2 / power), s)))
    return out


def loft(rings, mat: str, caps: Tuple[bool, bool] = (True, True), smooth_deg: float = 50.0) -> Part:
    """Closed rings (first point repeated last) joined into a tube."""
    r = np.array(rings, float)
    part = Part(smooth_deg)
    grid(r, mat, part)
    for use, ring in ((caps[0], r[0]), (caps[1], r[-1])):
        if use:
            c = ring[:-1].mean(0)
            ax = ring[0] - c
            ax /= max(np.linalg.norm(ax), 1e-9)
            nrm = np.cross(ring[1] - c, ring[0] - c)
            nrm /= max(np.linalg.norm(nrm), 1e-9)
            ay = np.cross(nrm, ax)
            ch = part.new_chart()
            outer = ring[:-1]
            for i in range(len(outer)):
                tri = (c, outer[i], outer[(i + 1) % len(outer)])
                part.tri(tri, [((q - c) @ ax, (q - c) @ ay) for q in tri], ch, mat)
            # Caps point away from the tube.
            other = r[-1] if ring is r[0] else r[0]
            away = c - other[:-1].mean(0)
            k = len(outer)
            for t in range(len(part.p) - k, len(part.p)):
                p = part.p[t]
                if np.dot(np.cross(p[1] - p[0], p[2] - p[0]), away) < 0:
                    part.p[t] = p[::-1].copy()
                    part.uv[t] = part.uv[t][::-1].copy()
    # The side grid has its own winding: orient it by its own signed volume.
    n_side = sum(1 for c in part.chart if c == 0)
    vol = 0.0
    centre = r[:, :-1].mean(1)
    for t in range(n_side):
        p = part.p[t]
        mid = p.mean(0)
        near = centre[np.argmin(np.linalg.norm(centre - mid, axis=1))]
        vol += float(np.dot(np.cross(p[1] - p[0], p[2] - p[0]), mid - near))
    if vol < 0:
        for t in range(n_side):
            part.p[t] = part.p[t][::-1].copy()
            part.uv[t] = part.uv[t][::-1].copy()
    return part


def tube(path, radius, segs: int, mat: str, caps=(True, True)) -> Part:
    """Round tube along `path`; `radius` is a number or one per point."""
    pts = np.array(path, float)
    rad = np.full(len(pts), radius, float) if np.isscalar(radius) else np.array(radius, float)
    tang = np.gradient(pts, axis=0)
    tang /= np.maximum(np.linalg.norm(tang, axis=1, keepdims=True), 1e-9)
    ref = np.array([0.0, 0.0, 1.0]) if abs(tang[0][2]) < 0.9 else np.array([1.0, 0.0, 0.0])
    x = np.cross(ref, tang[0])
    x /= np.linalg.norm(x)
    rings = []
    ang = np.linspace(0.0, 2.0 * math.pi, segs + 1)
    for p, t, r in zip(pts, tang, rad):
        x = x - t * float(x @ t)
        x /= np.linalg.norm(x)
        y = np.cross(t, x)
        rings.append([p + r * (math.cos(a) * x + math.sin(a) * y) for a in ang])
    return loft(rings, mat, caps)


def smooth_path(points, n: int):
    """Catmull-Rom curve through `points` with `n` samples per span."""
    p = np.array(points, float)
    p = np.vstack([2 * p[0] - p[1], p, 2 * p[-1] - p[-2]])
    out = []
    for i in range(1, len(p) - 2):
        for k in range(n):
            t = k / n
            a, b, c, d = p[i - 1], p[i], p[i + 1], p[i + 2]
            out.append(0.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (3 * b - a - 3 * c + d) * t**3))
    out.append(p[-2])
    return np.array(out)


# --------------------------------------------------------------------------
# Decal sheet: labels and dial faces painted with PIL in panel millimetres
# --------------------------------------------------------------------------
FONT_FILES = (
    "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
)


class DecalSheet:
    def __init__(self, size: int = 6144, px_per_mm: float = 4.0):
        self.size = size
        self.ppm = px_per_mm
        self.img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        self.draw = ImageDraw.Draw(self.img)
        self.x, self.y, self.row = 16, 16, 0
        self.fonts: Dict[int, ImageFont.FreeTypeFont] = {}

    def font(self, px: int):
        if px not in self.fonts:
            for f in FONT_FILES:
                try:
                    self.fonts[px] = ImageFont.truetype(f, px)
                    break
                except OSError:
                    continue
            else:
                raise RuntimeError("no label font found; install Liberation Sans or DejaVu Sans")
        return self.fonts[px]

    def area(self, w_mm: float, h_mm: float) -> "Area":
        w, h = int(math.ceil(w_mm * self.ppm)) + 8, int(math.ceil(h_mm * self.ppm)) + 8
        if self.x + w > self.size:
            self.x, self.y, self.row = 16, self.y + self.row + 4, 0
        if self.y + h > self.size:
            raise RuntimeError("decal sheet is full")
        a = Area(self, self.x + 4, self.y + 4, w_mm, h_mm)
        self.x += w + 4
        self.row = max(self.row, h)
        return a


class Area:
    """A rectangle of the sheet addressed in millimetres from its centre."""

    def __init__(self, sheet: DecalSheet, px: int, py: int, w: float, h: float):
        self.s, self.px, self.py, self.w, self.h = sheet, px, py, w, h

    def at(self, x: float, y: float) -> Tuple[float, float]:
        return self.px + (x + self.w / 2) * self.s.ppm, self.py + (self.h / 2 - y) * self.s.ppm

    def uv(self, x: float, y: float) -> Tuple[float, float]:
        px, py = self.at(min(max(x, -self.w / 2), self.w / 2), min(max(y, -self.h / 2), self.h / 2))
        return px / self.s.size, 1.0 - py / self.s.size

    def text(self, x, y, s: str, size: float = 3.6, fill=(214, 218, 214, 255), anchor="mm") -> None:
        px, py = self.at(x, y)
        self.s.draw.multiline_text(
            (px, py), s, font=self.s.font(max(6, int(size * 1.38 * self.s.ppm))), fill=fill,
            anchor=anchor, align="center", spacing=int(0.25 * size * self.s.ppm))

    def rect(self, x, y, w, h, fill=None, outline=None, width: float = 0.5, r: float = 0.0) -> None:
        x0, y0 = self.at(x - w / 2, y + h / 2)
        x1, y1 = self.at(x + w / 2, y - h / 2)
        self.s.draw.rounded_rectangle((x0, y0, x1, y1), radius=r * self.s.ppm, fill=fill, outline=outline,
                                      width=max(1, int(width * self.s.ppm)))

    def disc(self, x, y, r, fill=None, outline=None, width: float = 0.5) -> None:
        cx, cy = self.at(x, y)
        q = r * self.s.ppm
        self.s.draw.ellipse((cx - q, cy - q, cx + q, cy + q), fill=fill, outline=outline,
                            width=max(1, int(width * self.s.ppm)))

    def line(self, pts, fill=(214, 218, 214, 255), width: float = 0.5) -> None:
        self.s.draw.line([self.at(*p) for p in pts], fill=fill, width=max(1, int(width * self.s.ppm)), joint="curve")

    def arc(self, x, y, r, a0, a1, fill, width: float) -> None:
        """Arc between clockwise-from-top angles in degrees."""
        cx, cy = self.at(x, y)
        q = r * self.s.ppm
        self.s.draw.arc((cx - q, cy - q, cx + q, cy + q), a0 - 90, a1 - 90, fill=fill, width=max(1, int(width * self.s.ppm)))

    def poly(self, pts, fill) -> None:
        self.s.draw.polygon([self.at(*p) for p in pts], fill=fill)


# --------------------------------------------------------------------------
# Builder
# --------------------------------------------------------------------------
class Placed:
    __slots__ = ("p", "n", "bake_p", "bake_n", "uv", "decal", "chart", "mat", "atlas", "slot", "copy", "density")


class Builder:
    def __init__(self, high: bool, atlas_px: Dict[str, int]):
        self.high = high
        self.atlas_px = atlas_px
        self.sheet = DecalSheet()
        self.nodes: Dict[str, List[Placed]] = {}
        self.pivots: Dict[str, np.ndarray] = {}
        self.parts: Dict[str, Tuple[np.ndarray, np.ndarray]] = {}
        self.slots: Dict[str, int] = {}
        self.slot_charts: List[Tuple[str, np.ndarray, np.ndarray, float]] = []

    def seg(self, high: int, potato: int) -> int:
        return high if self.high else potato

    def add(self, part: Part, m: np.ndarray, node: str = "cockpit_tub", atlas: str = "panel",
            key: Optional[str] = None, density: float = 1.0,
            decal: Optional[Callable[[np.ndarray, np.ndarray], Optional[Tuple[float, float]]]] = None,
            bake_m: Optional[np.ndarray] = None) -> None:
        """Places `part` (mm) with `m` (metres, Blender world). Parts with the
        same `key` must be identical; they share one piece of the atlas.
        A part that moves can stand at `bake_m` while the light is baked, so
        that it leaves no shadow behind."""
        if not part.p:
            return
        pl = Placed()
        local = np.array(part.p)
        nrm = part.normals()

        def placed(at):
            n = nrm @ at[:3, :3].T
            return local @ (at[:3, :3].T * MM) + at[:3, 3], n / np.maximum(np.linalg.norm(n, axis=2, keepdims=True), 1e-12)

        pl.p, pl.n = placed(m)
        pl.bake_p, pl.bake_n = (pl.p, pl.n) if bake_m is None else placed(bake_m)
        pl.uv = np.array(part.uv)
        pl.chart = np.array(part.chart)
        pl.mat = part.mat
        pl.atlas = atlas
        pl.density = density
        pl.decal = np.zeros((len(local), 3, 2))
        if decal is not None:
            for t in range(len(local)):
                for k in range(3):
                    d = decal(local[t, k], nrm[t, k])
                    pl.decal[t, k] = NO_DECAL if d is None else d
        if key is not None and (atlas, key) in self.slots:
            pl.slot, pl.copy = self.slots[(atlas, key)], True
        else:
            pl.slot, pl.copy = len(self.slot_charts), False
            self.slot_charts.append((atlas, pl.uv, pl.chart, density))
            if key is not None:
                self.slots[(atlas, key)] = pl.slot
        self.nodes.setdefault(node, []).append(pl)

    # ---- packing -------------------------------------------------------
    def pack(self) -> Dict[str, float]:
        """Shelf-packs every chart; returns texels per millimetre by atlas."""
        self.place: Dict[Tuple[int, int], Tuple[float, float, bool, float, float, float]] = {}
        result = {}
        for atlas, size in self.atlas_px.items():
            pad = 4 if size >= 2048 else 2
            charts = []
            for slot, (a, uv, ch, dens) in enumerate(self.slot_charts):
                if a != atlas:
                    continue
                for c in np.unique(ch):
                    q = uv[ch == c].reshape(-1, 2)
                    lo, hi = q.min(0), q.max(0)
                    charts.append((slot, int(c), lo, (hi - lo) * dens, dens))
            if not charts:
                continue
            lo_s, hi_s = 0.05, 12.0
            best = None
            for _ in range(18):
                s = 0.5 * (lo_s + hi_s)
                got = self._shelves(charts, s, size, pad)
                if got is None:
                    hi_s = s
                else:
                    lo_s, best = s, (s, got)
            s, got = best
            self.place.update(got)
            result[atlas] = s
        return result

    def biggest(self, count: int = 12) -> List[str]:
        """Parts that take the most atlas area, for tuning densities."""
        rows = []
        for slot, (atlas, uv, ch, dens) in enumerate(self.slot_charts):
            area = 0.0
            for c in np.unique(ch):
                q = uv[ch == c].reshape(-1, 2)
                area += float(np.prod((q.max(0) - q.min(0)) * dens))
            rows.append((area / 1e6, atlas, slot, len(uv), dens))
        rows.sort(reverse=True)
        total = {a: sum(r[0] for r in rows if r[1] == a) for a in self.atlas_px}
        return [f"totals m2 {total}"] + [f"{r[0]:.3f} m2 {r[1]} slot {r[2]} tris {r[3]} density {r[4]}" for r in rows[:count]]

    @staticmethod
    def _shelves(charts, s: float, size: int, pad: int):
        items = []
        for slot, c, lo, ext, dens in charts:
            w, h = ext[0] * s, ext[1] * s
            turn = h > w
            if turn:
                w, h = h, w
            items.append((math.ceil(h) + 1 + 2 * pad, math.ceil(w) + 1 + 2 * pad, slot, c, lo, turn, dens))
        items.sort(key=lambda i: (-i[0], -i[1]))
        shelves: List[List[int]] = []
        out = {}
        top = 0
        for h, w, slot, c, lo, turn, dens in items:
            if w > size:
                return None
            for sh in shelves:
                if sh[2] + w <= size and h <= sh[1] and h > 0.55 * sh[1] - 4:
                    break
            else:
                if top + h > size:
                    return None
                sh = [top, h, 0]
                shelves.append(sh)
                top += h
            out[(slot, c)] = (sh[2] + pad + 0.5, sh[0] + pad + 0.5, turn, lo[0], lo[1], s * dens)
            sh[2] += w
        return out

    def atlas_uv(self, pl: Placed) -> np.ndarray:
        size = self.atlas_px[pl.atlas]
        out = np.empty_like(pl.uv)
        for c in np.unique(pl.chart):
            x, y, turn, u0, v0, s = self.place[(pl.slot, int(c))]
            sel = pl.chart == c
            q = pl.uv[sel]
            a, b = (q[..., 0] - u0) * s, (q[..., 1] - v0) * s
            if turn:
                a, b = b, a
            out[sel] = np.stack([(x + a) / size, (y + b) / size], -1)
        if pl.copy:
            out[..., 0] += 1.0  # Next tile: same texels when sampled, skipped when baking.
        return out

    # ---- meshes --------------------------------------------------------
    def mesh(self, name: str, placed: Sequence[Placed], mats: Dict[Tuple[str, str], bpy.types.Material],
             world_to_local: np.ndarray, for_bake: bool) -> bpy.types.Object:
        p = np.concatenate([x.bake_p if for_bake else x.p for x in placed]).reshape(-1, 3)
        n = np.concatenate([x.bake_n if for_bake else x.n for x in placed]).reshape(-1, 3)
        uv = np.concatenate([self.atlas_uv(x) for x in placed]).reshape(-1, 2)
        dec = np.concatenate([x.decal for x in placed]).reshape(-1, 2)
        p = p @ world_to_local[:3, :3].T + world_to_local[:3, 3]
        n = n @ world_to_local[:3, :3].T
        slots: List[bpy.types.Material] = []
        index: List[int] = []
        for x in placed:
            for mt in x.mat:
                m = mats[(x.atlas, mt)]
                if m not in slots:
                    slots.append(m)
                index.append(slots.index(m))
        me = bpy.data.meshes.new(name)
        me.from_pydata(p.tolist(), [], np.arange(len(p)).reshape(-1, 3).tolist())
        for m in slots:
            me.materials.append(m)
        me.polygons.foreach_set("material_index", index)
        me.polygons.foreach_set("use_smooth", [True] * len(index))
        layer = me.uv_layers.new(name="UVMap")
        layer.data.foreach_set("uv", uv.ravel())
        if for_bake:
            layer2 = me.uv_layers.new(name="decal")
            layer2.data.foreach_set("uv", dec.ravel())
        me.update()
        me.normals_split_custom_set([tuple(v) for v in n])
        ob = bpy.data.objects.new(name, me)
        bpy.context.scene.collection.objects.link(ob)
        return ob

    def triangles(self) -> Dict[str, int]:
        return {k: sum(len(x.p) for x in v) for k, v in self.nodes.items()}


# --------------------------------------------------------------------------
# Procedural materials, baked to albedo, normal, roughness/metal and light
# --------------------------------------------------------------------------
class Surface:
    """Paint, fabric or metal. Colours are linear."""

    def __init__(self, color, rough=0.6, metal=0.0, wear=0.0, wear_color=(0.42, 0.42, 0.40), wear_metal=0.7,
                 grain=0.0, grain_mm=2.0, weave=0.0, stripes=None, mottle=0.08):
        self.__dict__.update(locals())


class Baker:
    def __init__(self, surfaces: Dict[str, Surface], sheet: Image.Image, atlas_px: Dict[str, int]):
        self.surfaces = surfaces
        self.atlas_px = atlas_px
        self.sheet = to_blender(sheet, "decal_sheet", "sRGB")
        self.mats: Dict[Tuple[str, str], bpy.types.Material] = {}
        self.outs: Dict[Tuple[str, str], dict] = {}
        for atlas in atlas_px:
            for name in surfaces:
                self.mats[(atlas, name)] = self._material(atlas, name)

    def _material(self, atlas: str, name: str) -> bpy.types.Material:
        s = self.surfaces[name]
        mat = bpy.data.materials.new(f"src_{atlas}_{name}")
        mat.use_nodes = True
        nt = mat.node_tree
        nt.nodes.clear()
        new, link = nt.nodes.new, nt.links.new

        def math_node(op, a, b=0.0, c=0.0):
            n = new("ShaderNodeMath")
            n.operation = op
            for i, v in enumerate((a, b, c)):
                if hasattr(v, "links"):
                    link(v, n.inputs[i])
                else:
                    n.inputs[i].default_value = v
            return n.outputs[0]

        def mix(fac, a, b):
            n = new("ShaderNodeMix")
            n.data_type = "RGBA"
            for sock, v in ((n.inputs[0], fac), (n.inputs[6], a), (n.inputs[7], b)):
                if hasattr(v, "links"):
                    link(v, sock)
                else:
                    sock.default_value = v if not isinstance(v, tuple) else (*v[:3], 1.0)
            return n.outputs[2]

        def noise(per_m, detail=3.0):
            n = new("ShaderNodeTexNoise")
            n.inputs["Scale"].default_value = per_m
            n.inputs["Detail"].default_value = detail
            link(geo.outputs["Position"], n.inputs["Vector"])
            return n.outputs[0]

        geo = new("ShaderNodeNewGeometry")
        bevel = new("ShaderNodeBevel")
        bevel.samples = 4
        bevel.inputs["Radius"].default_value = 0.0011
        dot = new("ShaderNodeVectorMath")
        dot.operation = "DOT_PRODUCT"
        link(bevel.outputs[0], dot.inputs[0])
        link(geo.outputs["Normal"], dot.inputs[1])
        edge = math_node("SUBTRACT", 1.0, dot.outputs["Value"])

        blotch = math_node("SUBTRACT", noise(14.0, 5.0), 0.5)
        gain = math_node("ADD", 1.0, math_node("MULTIPLY", blotch, 4.0 * s.mottle))
        base = mix(0.0, tuple(s.color), tuple(s.color))
        if s.stripes:
            wave = new("ShaderNodeTexWave")
            wave.bands_direction = "DIAGONAL"
            wave.inputs["Scale"].default_value = s.stripes[0]
            link(geo.outputs["Position"], wave.inputs["Vector"])
            base = mix(math_node("GREATER_THAN", wave.outputs[1], 0.5), tuple(s.color), tuple(s.stripes[1]))
        shade = new("ShaderNodeVectorMath")
        shade.operation = "SCALE"
        link(base, shade.inputs[0])
        link(gain, shade.inputs["Scale"])
        col = shade.outputs[0]
        rough = math_node("ADD", s.rough, math_node("MULTIPLY", blotch, 0.25))
        metal = s.metal
        if s.wear > 0:
            chips = math_node("SMOOTH_MIN", 1.0, math_node("MULTIPLY", edge, 6.0), 0.1)
            spots = math_node("MULTIPLY", chips, math_node("GREATER_THAN", noise(160.0, 4.0), 0.62 - 0.22 * s.wear))
            spots = math_node("MULTIPLY", spots, s.wear)
            col = mix(spots, col, tuple(s.wear_color))
            rough = math_node("SUBTRACT", rough, math_node("MULTIPLY", spots, 0.2))
            metal = math_node("ADD", s.metal, math_node("MULTIPLY", spots, s.wear_metal))

        uv = new("ShaderNodeUVMap")
        uv.uv_map = "decal"
        tex = new("ShaderNodeTexImage")
        tex.image = self.sheet
        tex.extension = "CLIP"
        link(uv.outputs[0], tex.inputs[0])
        col = mix(tex.outputs["Alpha"], col, tex.outputs["Color"])

        height = None
        if s.weave > 0:
            waves = []
            for axis in ("X", "Y", "Z"):
                w = new("ShaderNodeTexWave")
                w.bands_direction = axis
                w.inputs["Scale"].default_value = 60.0
                link(geo.outputs["Position"], w.inputs["Vector"])
                waves.append(w.outputs[1])
            height = math_node("MULTIPLY", math_node("ADD", math_node("ADD", waves[0], waves[1]), waves[2]), s.weave)
        if s.grain > 0:
            g = math_node("MULTIPLY", noise(1000.0 / s.grain_mm, 2.0), s.grain)
            height = g if height is None else math_node("ADD", height, g)
        nrm = bevel.outputs[0]
        if height is not None:
            bump = new("ShaderNodeBump")
            bump.inputs["Distance"].default_value = 0.001
            bump.inputs["Strength"].default_value = 1.0
            link(height, bump.inputs["Height"])
            link(nrm, bump.inputs["Normal"])
            nrm = bump.outputs[0]

        emit_col = new("ShaderNodeEmission")
        link(col, emit_col.inputs[0])
        orm = new("ShaderNodeCombineColor")
        orm.inputs[0].default_value = 0.0
        link(rough, orm.inputs[1])
        if hasattr(metal, "links"):
            link(metal, orm.inputs[2])
        else:
            orm.inputs[2].default_value = metal
        emit_orm = new("ShaderNodeEmission")
        link(orm.outputs[0], emit_orm.inputs[0])
        bsdf = new("ShaderNodeBsdfDiffuse")
        link(nrm, bsdf.inputs["Normal"])
        white = new("ShaderNodeBsdfDiffuse")
        white.inputs[0].default_value = (0.35, 0.35, 0.35, 1.0)
        link(nrm, white.inputs["Normal"])
        out = new("ShaderNodeOutputMaterial")
        target = new("ShaderNodeTexImage")
        nt.nodes.active = target
        self.outs[(atlas, name)] = {
            "nt": nt, "out": out.inputs[0], "target": target,
            "albedo": emit_col.outputs[0], "orm": emit_orm.outputs[0], "normal": bsdf.outputs[0], "light": white.outputs[0],
        }
        return mat

    def bake(self, ob: bpy.types.Object, kind: str, div: int, samples: int) -> Dict[str, np.ndarray]:
        """Bakes one pass of every atlas; returns float RGBA rows, bottom first."""
        sc = bpy.context.scene
        sc.render.engine = "CYCLES"
        sc.cycles.device = "CPU"
        sc.cycles.samples = samples
        sc.cycles.use_adaptive_sampling = False
        images = {}
        for atlas, px in self.atlas_px.items():
            n = px // div
            img = bpy.data.images.new(f"bake_{atlas}_{kind}", n, n, alpha=False, float_buffer=True)
            img.colorspace_settings.name = "Non-Color"
            images[atlas] = img
        for (atlas, _), o in self.outs.items():
            o["nt"].links.new(o[kind], o["out"])
            o["target"].image = images[atlas]
        bpy.ops.object.select_all(action="DESELECT")
        ob.select_set(True)
        bpy.context.view_layer.objects.active = ob
        ob.data.uv_layers.active = ob.data.uv_layers["UVMap"]
        margin = 6 if div == 1 else 4
        if kind == "normal":
            bpy.ops.object.bake(type="NORMAL", normal_space="TANGENT", margin=margin, use_clear=True)
        elif kind == "light":
            bpy.ops.object.bake(type="DIFFUSE", pass_filter={"DIRECT", "INDIRECT"}, margin=margin, use_clear=True)
        else:
            bpy.ops.object.bake(type="EMIT", margin=margin, use_clear=True)
        out = {}
        for atlas, img in images.items():
            n = img.size[0]
            buf = np.empty(n * n * 4, np.float32)
            img.pixels.foreach_get(buf)
            out[atlas] = buf.reshape(n, n, 4)
            bpy.data.images.remove(img)
        return out


def sky_world(up: float = 1.0, down: float = 0.12) -> None:
    """White sky above, dim ground below: the light bake measures sky access."""
    world = bpy.data.worlds.new("bake_sky")
    bpy.context.scene.world = world
    world.use_nodes = True
    nt = world.node_tree
    nt.nodes.clear()
    geo = nt.nodes.new("ShaderNodeNewGeometry")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    ramp = nt.nodes.new("ShaderNodeMapRange")
    ramp.inputs["From Min"].default_value = 0.15
    ramp.inputs["From Max"].default_value = -0.15
    ramp.inputs["To Min"].default_value = down
    ramp.inputs["To Max"].default_value = up
    bg = nt.nodes.new("ShaderNodeBackground")
    out = nt.nodes.new("ShaderNodeOutputWorld")
    nt.links.new(geo.outputs["Incoming"], sep.inputs[0])
    nt.links.new(sep.outputs[2], ramp.inputs[0])
    nt.links.new(ramp.outputs[0], bg.inputs["Strength"])
    nt.links.new(bg.outputs[0], out.inputs[0])


def linear_to_srgb(x: np.ndarray) -> np.ndarray:
    x = np.clip(x, 0.0, 1.0)
    return np.where(x <= 0.0031308, x * 12.92, 1.055 * np.power(x, 1 / 2.4) - 0.055)


def quantise(x: np.ndarray, bits: int) -> np.ndarray:
    """Rounds to `bits` per channel. PNG packs the result far better, and the
    renderer dithers its output, so the steps do not show."""
    n = (1 << bits) - 1
    return np.round(np.round(np.clip(x, 0, 1) * n) / n * 255.0).astype(np.uint8)


def to_pil(rows_bottom_first: np.ndarray) -> Image.Image:
    return Image.fromarray(rows_bottom_first[::-1].copy(), "RGB")


def to_blender(img: Image.Image, name: str, colorspace: str) -> bpy.types.Image:
    """Copies a PIL image into a packed Blender image."""
    rgba = np.asarray(img.convert("RGBA"), np.float32)[::-1] / 255.0
    out = bpy.data.images.new(name, img.width, img.height, alpha=True)
    out.colorspace_settings.name = colorspace
    out.pixels.foreach_set(rgba.ravel().copy())
    out.update()
    out.pack()
    return out


def soften(a: np.ndarray, radius: float) -> np.ndarray:
    """Slight blur to hide sampling noise in the light bake."""
    im = Image.fromarray(np.clip(a * 255.0, 0, 255).astype(np.uint8))
    return np.asarray(im.filter(ImageFilter.GaussianBlur(radius)), np.float32) / 255.0
