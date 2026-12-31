"""Texture painting for the F-16C exterior (`f16c_external.py`).

Every texel of the atlas knows its place on the airframe, so paint, panel
lines, rivets, stencils and wear are written as functions of position in
metres and cross chart borders without seams. The same height field gives the
normal map; Cycles supplies the occlusion.
"""

from __future__ import annotations

import io
import math

import numpy as np
from mathutils import Vector
from PIL import Image, ImageDraw, ImageFont

import airframe_kit as ak
from cockpit_kit import linear_to_srgb

# Federal Standard 595 greys, sRGB 0..255.
DARK = (90, 96, 101)  # 36118 gunship grey, upper surfaces
MID = (124, 130, 134)  # 36270 neutral grey, nose, fin and tail
LIGHT = (152, 158, 162)  # 36375 light ghost grey, lower surfaces

# Surface: colour, roughness, metalness, edge wear 0..1.
SURF = {
    "innards": ((86, 91, 95), 0.60, 0.0, 0.2), "bay": ((205, 208, 203), 0.50, 0.0, 0.5), "door_in": ((205, 208, 203), 0.48, 0.0, 0.4),
    "brake_in": ((200, 203, 198), 0.50, 0.0, 0.4), "white": ((214, 217, 214), 0.34, 0.0, 0.5), "steel": ((132, 134, 136), 0.36, 0.9, 0.2),
    "chrome": ((206, 208, 210), 0.14, 1.0, 0.0), "tyre": ((38, 38, 39), 0.86, 0.0, 0.0), "hub": ((206, 209, 206), 0.38, 0.0, 0.5),
    "brake": ((74, 70, 68), 0.55, 0.6, 0.2), "rubber": ((32, 32, 34), 0.70, 0.0, 0.0), "black": ((36, 37, 39), 0.60, 0.0, 0.1),
    "lens": ((225, 230, 235), 0.10, 0.2, 0.0), "red": ((190, 22, 18), 0.18, 0.0, 0.0), "green": ((16, 150, 70), 0.18, 0.0, 0.0), "white_lamp": ((232, 232, 226), 0.15, 0.0, 0.0),
    "duct": ((208, 210, 208), 0.40, 0.0, 0.2), "fan": ((120, 122, 126), 0.35, 0.8, 0.0), "petal": ((112, 110, 108), 0.42, 0.75, 0.2),
    "petal_in": ((88, 80, 73), 0.62, 0.45, 0.0), "seal": ((78, 74, 71), 0.50, 0.7, 0.0), "liner": ((104, 92, 80), 0.65, 0.35, 0.0),
    "burner": ((96, 84, 72), 0.55, 0.6, 0.0), "turbine": ((60, 56, 54), 0.60, 0.6, 0.0), "hook": ((210, 210, 206), 0.45, 0.0, 0.5),
    "frame": ((70, 75, 79), 0.55, 0.0, 0.2), "vest": ((86, 92, 70), 0.88, 0.0, 0.0), "suit": ((104, 112, 88), 0.90, 0.0, 0.0),
    "glove": ((96, 104, 84), 0.85, 0.0, 0.0), "strap": ((150, 146, 128), 0.85, 0.0, 0.0), "helmet": ((168, 172, 174), 0.40, 0.0, 0.0),
    "visor": ((20, 20, 24), 0.08, 0.0, 0.0), "mask": ((62, 66, 64), 0.75, 0.0, 0.0), "hose": ((70, 74, 72), 0.75, 0.0, 0.0),
    "msl": ((158, 163, 166), 0.45, 0.0, 0.1), "seeker": ((44, 40, 42), 0.10, 0.1, 0.0), "gun": ((48, 48, 50), 0.60, 0.5, 0.0),
    "podglass": ((20, 22, 28), 0.08, 0.2, 0.0), "probe": ((120, 124, 128), 0.40, 0.5, 0.0), "antenna": ((140, 146, 150), 0.55, 0.0, 0.1),
    "rail": ((128, 134, 138), 0.52, 0.0, 0.3), "tankfin": ((150, 156, 160), 0.55, 0.0, 0.2), "tank": ((150, 156, 160), 0.55, 0.0, 0.1),
    "pod": ((140, 146, 150), 0.52, 0.0, 0.1), "ventral": ((138, 144, 148), 0.56, 0.0, 0.2), "aftpaint": ((138, 144, 148), 0.56, 0.0, 0.1),
    "well": ((22, 23, 24), 0.85, 0.0, 0.0), "cockpit": ((90, 92, 94), 0.65, 0.0, 0.0),
}
# Turns noise lattices off the airframe's axes, so they do not read as squares.
TURN = np.linalg.qr(np.array([[2.0, 1.0, 0.3], [-1.0, 2.0, 0.7], [0.4, -0.8, 2.2]]))[0]
PAINTED = ("fus", "aft", "nac", "wing", "fin", "stab")
SKIN = PAINTED + ("tank", "pod", "ventral", "rail", "tankfin", "msl", "aftpaint", "antenna")


def lin(c):
    c = np.asarray(c, np.float32) / 255.0
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def step(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def mix(a, b, t):
    t = np.asarray(t)[..., None] if np.ndim(a) > np.ndim(t) or np.ndim(b) > np.ndim(t) else t
    return a + (np.asarray(b) - a) * t


class Decal:
    """RGBA picture laid flat on the airframe by a planar projection."""

    def __init__(self, axes, lo, hi, img, facing, classes, flip=False):
        self.axes, self.lo, self.hi, self.img = axes, np.array(lo, float), np.array(hi, float), img
        self.facing, self.classes, self.flip = facing, classes, flip

    def apply(self, tx, col, rough):
        a, b = self.axes
        u = (tx.p[:, a] - self.lo[0]) / (self.hi[0] - self.lo[0])
        v = (tx.p[:, b] - self.lo[1]) / (self.hi[1] - self.lo[1])
        if self.flip:
            u = 1 - u
        ax, sg = self.facing
        sel = np.nonzero((u > 0) & (u < 1) & (v > 0) & (v < 1) & (tx.n[:, ax] * sg > 0.35) & tx.any(*self.classes))[0]
        if not len(sel):
            return
        h, w = self.img.shape[:2]
        x, y = u[sel] * w - 0.5, (1 - v[sel]) * h - 0.5
        x0, y0 = np.floor(x).astype(int), np.floor(y).astype(int)
        fx, fy = (x - x0)[:, None], (y - y0)[:, None]
        g = lambda i, j: self.img[np.clip(j, 0, h - 1), np.clip(i, 0, w - 1)]  # noqa: E731
        c = (g(x0, y0) * (1 - fx) + g(x0 + 1, y0) * fx) * (1 - fy) + (g(x0, y0 + 1) * (1 - fx) + g(x0 + 1, y0 + 1) * fx) * fy
        al = c[:, 3:4]
        col[sel] = col[sel] * (1 - al) + c[:, :3]
        rough[sel] += (0.55 - rough[sel]) * al[:, 0]


def premultiply(img: Image.Image, texels: float, px: float) -> np.ndarray:
    """Linear premultiplied RGBA, prefiltered from `px` to `texels` per metre."""
    a = np.asarray(img.convert("RGBA"), np.float32)
    rgb, al = lin(a[..., :3]), a[..., 3:] / 255
    out = np.concatenate([rgb * al, al], -1)
    k = max(1, int(round(px / texels)))
    h, w = out.shape[0] // k * k, out.shape[1] // k * k
    return out[:h, :w].reshape(h // k, k, w // k, k, 4).mean((1, 3)) if k > 1 else out


def source_decals(src, tpm):
    """Markings that the source carries as thin meshes: tail code, badges and
    national insignia, drawn flat and layered from the skin outward."""
    glb = src.glb
    pal = np.asarray(Image.open(io.BytesIO(glb.image_bytes(glb.json["textures"][16]["source"]))).convert("RGB"))
    px = 900.0
    groups = {k: [] for k in ("side_L", "side_R", "top", "bottom")}
    for s in src.pieces["acc_1_0"]:
        q = s.p.reshape(-1, 3)
        lo, hi = q.min(0), q.max(0)
        c, d = (lo + hi) / 2, hi - lo
        fin = c[1] > 1.05 and c[2] < -3.5
        side = abs(c[0]) > 0.7 and (1.6 < c[2] < 3.0 and -0.72 < c[1] < -0.4 or -3.4 < c[2] < -2.5 and -0.1 < c[1] < 0.3)
        wing = 2.5 < abs(c[0]) < 3.6 and d[1] < 0.04 and -1.3 < c[2] < -0.5
        if (fin or side) and d[0] < 0.17:
            groups["side_L" if c[0] > 0 else "side_R"].append((abs(c[0]) if fin else 0.0, d[1] * d[2], s))
        elif wing:
            groups["top" if c[0] > 0 else "bottom"].append((0.0, d[0] * d[2], s))
    out = []
    for key, items in groups.items():
        # Big plates first, then what sits on them.
        items.sort(key=lambda i: -i[1])
        clusters = []
        for _, _, s in items:
            q = s.p.reshape(-1, 3)
            for cl in clusters:
                if np.linalg.norm(q.mean(0) - cl[0]) < 0.75:
                    cl[1].append(s)
                    break
            else:
                clusters.append((q.mean(0), [s]))
        for _, cl in clusters:
            a, b = (2, 1) if key.startswith("side") else (0, 2)
            q = np.concatenate([s.p.reshape(-1, 3) for s in cl])
            lo, hi = q[:, [a, b]].min(0) - 0.02, q[:, [a, b]].max(0) + 0.02
            w, h = ((hi - lo) * px).astype(int)
            im = Image.new("RGBA", (int(w), int(h)), (0, 0, 0, 0))
            dr = ImageDraw.Draw(im)
            for s in cl:
                uv = s.uv.reshape(-1, 2).mean(0)
                c = tuple(int(x) for x in pal[min(int(uv[1] % 1 * pal.shape[0]), pal.shape[0] - 1), min(int(uv[0] % 1 * pal.shape[1]), pal.shape[1] - 1)])
                for t in s.p:
                    dr.polygon([((x[a] - lo[0]) * px, (hi[1] - x[b]) * px) for x in t], fill=(*c, 255))
            face = {"side_L": (0, 1), "side_R": (0, -1), "top": (1, 1), "bottom": (1, -1)}[key]
            out.append(Decal((a, b), lo, hi, premultiply(im, tpm, px), face, ("fin", "aft", "fus", "nac", "wing")))
    return out


class Lettering:
    def __init__(self, font, tpm):
        self.font, self.tpm, self.out = font, tpm, []

    def text(self, s, centre, height, facing, classes, color=(48, 52, 55), angle=0.0, box=None):
        """Text about `centre`, reading correctly from outside. Sides use
        (z, y), top and bottom (x, z) with the nose up the page."""
        px = 1200.0
        f = ImageFont.truetype(self.font, int(height * px * 1.35))
        lines = s.split("\n")
        dims = [f.getbbox(t) for t in lines]
        w = max(d[2] - d[0] for d in dims) + 40
        lh = int(height * px * 1.35)
        im = Image.new("RGBA", (w, lh * len(lines) + 30), (0, 0, 0, 0))
        d = ImageDraw.Draw(im)
        if box:
            d.rectangle((2, 2, im.width - 3, im.height - 3), outline=(*box, 255), width=max(4, int(0.006 * px)))
        for i, t in enumerate(lines):
            d.text((w / 2, 12 + lh * (i + 0.5)), t, font=f, fill=(*color, 255), anchor="mm")
        self.image(im, centre, px, facing, classes, angle)

    def image(self, im, centre, px, facing, classes, angle=0.0):
        if angle:
            im = im.rotate(angle, expand=True, resample=Image.BICUBIC)
        ax, sg = facing
        a, b = (2, 1) if ax == 0 else (0, 2)
        half = np.array([im.width, im.height]) / px / 2
        c = np.array([centre[a], centre[b]], float)
        # Seen from port the nose is on the left; from above port is on the
        # left when the nose points up; from below it is on the right.
        flip = (ax == 0 and sg > 0) or (ax == 1 and sg > 0)
        self.out.append(Decal((a, b), c - half, c + half, premultiply(im, self.tpm, px), facing, classes, flip))


def stencils(font, tpm):
    t = Lettering(font, tpm)
    L, R, UP, DN = (0, 1), (0, -1), (1, 1), (1, -1)
    for f, sx in ((L, 1), (R, -1)):
        t.text("RESCUE", (0, 0.36, 4.78), 0.055, f, ("fus",), (200, 168, 40))
        arrow = Image.new("RGBA", (300, 110), (0, 0, 0, 0))
        ImageDraw.Draw(arrow).polygon([(0, 55), (90, 5), (90, 35), (298, 35), (298, 75), (90, 75), (90, 105)], fill=(200, 168, 40, 255))
        if sx < 0:
            arrow = arrow.transpose(Image.FLIP_LEFT_RIGHT)
        t.image(arrow, (0, 0.27, 4.78), 1200, f, ("fus",))
        # Ejection-seat triangle.
        tri = Image.new("RGBA", (190, 170), (0, 0, 0, 0))
        d = ImageDraw.Draw(tri)
        d.polygon([(2, 2), (188, 2), (95, 168)], fill=(170, 34, 30, 255))
        d.polygon([(42, 24), (148, 24), (95, 118)], fill=(226, 226, 222, 255))
        t.image(tri, (0, 0.33, 4.30), 1100, f, ("fus",))
        t.text("DANGER\nJET INTAKE", (0, -0.52, 3.72), 0.050, f, ("nac",), (165, 36, 32), box=(165, 36, 32))
        t.text("NO STEP", (0, -0.27, -4.2), 0.040, f, ("aft",))
        t.text("U.S. AIR FORCE", (0, 0.10, 2.35), 0.085, f, ("fus",), (70, 76, 80))
        t.text("FUEL VENT", (0, -0.62, -2.6), 0.034, f, ("nac", "aft"))
        t.text("JACK PAD", (0, -0.70, 1.05), 0.034, f, ("nac",))
        t.text("GROUND\nHERE", (0, -0.45, 1.9), 0.034, f, ("nac",))
        for x, z in ((1.85, -1.42), (2.9, -1.62), (3.9, -1.9)):
            t.text("NO STEP", (sx * x, 0, z), 0.050, UP, ("wing",), (140, 146, 150), angle=0)
        for x, z in ((2.2, 0.42), (3.4, -0.55)):
            t.text("NO STEP", (sx * x, 0, z), 0.045, UP, ("wing",), (140, 146, 150), angle=-39 * sx)
        t.text("NO PUSH", (sx * 2.0, 0, -5.80), 0.045, UP, ("stab",), (140, 146, 150))
        t.text("TIE DOWN", (sx * 0.45, 0, 1.4), 0.036, DN, ("nac",))
    t.text("DANGER  ARRESTING HOOK", (0, 0, -4.0), 0.040, DN, ("aft", "nac"), (165, 36, 32), angle=90)
    t.text("AIR REFUELING", (0, 0, -0.95), 0.050, UP, ("fus",), (170, 176, 180))
    return t.out


# --------------------------------------------------------------------------
# Panel plan: straight segments in side (z, y), top or bottom (x, z) view
# --------------------------------------------------------------------------
def rect(a0, a1, b0, b1):
    return [((a0, b0), (a1, b0)), ((a1, b0), (a1, b1)), ((a1, b1), (a0, b1)), ((a0, b1), (a0, b0))]


def panel_plan():
    """(view, classes, segments, half width in metres, rivets)."""
    side = []
    for z in (5.95, 5.35, 2.62, 1.72, 0.86, 0.02, -0.84, -1.72, -2.52, -3.36, -4.22, -4.95):
        side.append(((z, -0.35), (z, 1.0)))
    side += [((5.35, 0.16), (2.62, 0.17)), ((2.62, 0.38), (-3.36, 0.34)), ((-3.36, 0.18), (-4.95, 0.12)), ((5.95, 0.02), (3.2, 0.03))]
    boxes = []
    for r in ((5.62, 5.08, 0.20, 0.40), (4.62, 3.62, -0.02, 0.13), (3.42, 2.84, 0.20, 0.44), (2.42, 1.92, 0.44, 0.60), (1.50, 1.06, 0.12, 0.30),
              (0.62, 0.22, 0.40, 0.56), (-0.24, -0.62, 0.12, 0.29), (-1.06, -1.50, 0.40, 0.56), (-1.94, -2.32, 0.10, 0.28), (-2.74, -3.16, 0.36, 0.50), (-3.58, -4.02, 0.20, 0.36)):
        boxes += rect(*r)
    nac_side = [((z, -1.0), (z, -0.05)) for z in (3.95, 2.62, 1.80, 1.02, 0.10, -1.20, -1.95, -2.70, -3.40, -4.30)]
    nac_side += [((3.95, -0.30), (-4.3, -0.33))]
    nac_box = rect(2.40, 2.02, -0.58, -0.38) + rect(1.60, 1.22, -0.60, -0.42) + rect(-1.40, -1.78, -0.62, -0.42) + rect(-2.18, -2.50, -0.60, -0.44) + rect(-3.0, -3.28, -0.62, -0.46)
    aft_side = [((z, -0.9), (z, 0.7)) for z in (-3.36, -4.22, -4.95, -5.28)]
    top = [((-0.17, 2.62), (-0.17, -3.3)), ((0.17, 2.62), (0.17, -3.3)), ((-0.52, 1.72), (-0.52, -2.52)), ((0.52, 1.72), (0.52, -2.52))]
    top_box = rect(-0.12, 0.12, 2.40, 1.98) + rect(-0.12, 0.12, 0.35, -0.30) + rect(-0.10, 0.10, -0.62, -0.92) + rect(0.24, 0.46, 1.50, 1.12) + rect(-0.46, -0.24, 1.50, 1.12)
    top_box += rect(0.60, 0.90, 0.62, 0.20) + rect(-0.90, -0.60, 0.62, 0.20)
    bot = [((0.0, 2.2), (0.0, -4.2)), ((-0.42, 2.2), (-0.42, 0.84)), ((0.42, 2.2), (0.42, 0.84)), ((-0.40, -1.08), (-0.40, -4.2)), ((0.40, -1.08), (0.40, -4.2))]
    bot += [((-0.9, z), (0.9, z)) for z in (1.80, 1.02, -1.20, -1.95, -2.70, -3.40, -4.22)]
    bot_box = rect(0.08, 0.34, 1.62, 1.18) + rect(-0.34, -0.08, 1.62, 1.18) + rect(-0.14, 0.14, -1.40, -1.80) + rect(0.10, 0.34, -2.14, -2.52) + rect(-0.34, -0.10, -2.14, -2.52) + rect(-0.16, 0.16, -2.95, -3.22)
    wing, wing_box = [], []
    for sx in (1, -1):
        for f0, f1 in ((0.14, 0.14), (0.36, 0.36), (0.58, 0.58)):
            # Spars run at constant chord fraction between hinge lines.
            a = 1.05 + (-1.548 - 1.05) * f0
            b = -1.30 + (-1.96 + 1.30) * f1
            wing.append(((sx * 1.40, a), (sx * 4.50, b)))
        for x in (1.92, 2.48, 3.06, 3.62, 4.10):
            wing.append(((sx * x, 1.6 - 0.78 * (x - 1.2)), (sx * x, -1.60 - 0.14 * (x - 1.4))))
        wing.append(((sx * 3.62, -1.86), (sx * 3.62, -2.34)))
        for x, z in ((2.18, -0.10), (2.76, -0.55), (3.34, -0.92)):
            wing_box += rect(sx * (x - 0.12), sx * (x + 0.12), z + 0.10, z - 0.10)
    fin = []
    for f in (0.12, 0.42, 0.72):
        fin.append(((-2.80 + f * -1.75, 0.98), (-5.02 + f * -0.95, 2.86)))
    for y in (1.02, 1.46, 1.92, 2.38, 2.80):
        fin.append(((-2.6, y), (-6.6, y)))
    fin_box = rect(-3.72, -4.12, 1.12, 1.34) + rect(-4.48, -4.78, 2.02, 2.24) + rect(-1.6, -2.3, 0.66, 0.78) + rect(-3.0, -3.7, 0.64, 0.80) + rect(-4.7, -5.2, 0.60, 0.92)
    stab = []
    for sx in (1, -1):
        stab += [((sx * 1.10, -3.95), (sx * 2.78, -5.45)), ((sx * 1.10, -5.55), (sx * 2.78, -5.72)), ((sx * 1.45, -3.9), (sx * 1.45, -6.0)), ((sx * 2.05, -4.4), (sx * 2.05, -6.0))]
    return [
        ("side", ("fus",), side, 0.0020, True), ("side", ("fus",), boxes, 0.0024, True),
        ("side", ("nac",), nac_side, 0.0020, True), ("side", ("nac",), nac_box, 0.0024, True), ("side", ("aft",), aft_side, 0.0022, True),
        ("top", ("fus",), top + [((-0.62, z), (0.62, z)) for z in (2.62, 1.72, 0.86, 0.02, -0.84, -1.72, -2.52, -3.36, -4.22)], 0.0020, True), ("top", ("fus",), top_box, 0.0026, True),
        ("bottom", ("nac", "aft"), bot, 0.0020, True), ("bottom", ("nac",), bot_box, 0.0024, True),
        ("both", ("wing",), wing, 0.0020, True), ("both", ("wing",), wing_box, 0.0022, True),
        ("side", ("fin",), fin, 0.0020, True), ("side", ("fin",), fin_box, 0.0022, True), ("both", ("stab",), stab, 0.0020, True),
        ("side", ("tank",), [((z, -1.3), (z, -0.4)) for z in (2.05, 1.10, -0.55, -1.30)], 0.0022, True),
        ("side", ("pod",), [((z, -1.2), (z, -0.8)) for z in (3.0, 2.75, 2.2, 1.7)], 0.0018, False),
    ]


# --------------------------------------------------------------------------
# Painting
# --------------------------------------------------------------------------
class Texels:
    def any(self, *names):
        key = tuple(names)
        if key not in self._cache:
            ids = [i for i, n in enumerate(self.names) if n in names]
            self._cache[key] = np.isin(self.mat, ids)
        return self._cache[key]


def sample(uniq, scale, size):
    """Finds the place on the airframe of every texel in the atlas."""
    p = np.concatenate([q.p for q in uniq])
    n = np.concatenate([q.n for q in uniq])
    uv = np.concatenate([q.uv for q in uniq])
    edge = np.concatenate([q.edge for q in uniq])
    names = sorted({x for q in uniq for x in q.mat})
    mat = np.concatenate([[names.index(x) for x in q.mat] for q in uniq])
    dens = np.concatenate([np.full(len(q.p), q.density) for q in uniq])
    owner, bary = ak.rasterize(uv, size)
    mask = owner >= 0
    own, w = owner[mask], bary[mask].astype(np.float64)
    tx = Texels()
    tx._cache, tx.names, tx.mat = {}, names, mat[own]
    cw = np.clip(w, 0, 1)
    cw /= cw.sum(1, keepdims=True)
    tx.p = np.einsum("ij,ijk->ik", w, p[own])
    tx.n = np.einsum("ij,ijk->ik", cw, n[own])
    tx.n /= np.maximum(np.linalg.norm(tx.n, axis=1, keepdims=True), 1e-9)
    px = 1.0 / (dens[own] * scale * size)  # metres per texel
    return tx, own, w, px, mask, names, (p, n, uv, edge)


def base_colours(tx, names):
    col = np.zeros((len(tx.mat), 3), np.float32)
    rough, metal, wear = np.zeros(len(tx.mat), np.float32), np.zeros(len(tx.mat), np.float32), np.zeros(len(tx.mat), np.float32)
    for i, nm in enumerate(names):
        s = tx.mat == i
        c, r, k, e = SURF.get(nm, (MID, 0.58, 0.0, 0.25))
        col[s], rough[s], metal[s], wear[s] = lin(c), r, k, e
    return col, rough, metal, wear


def panel_lines(tx, plan, px):
    """How much of each texel is panel line, and how much rivet."""
    P, Nn = tx.p, tx.n
    line, rivet = np.zeros(len(tx.p), np.float32), np.zeros(len(tx.p), np.float32)
    views = {"side": (2, 1, lambda: np.abs(Nn[:, 0]) > 0.42), "top": (0, 2, lambda: Nn[:, 1] > 0.55), "bottom": (0, 2, lambda: Nn[:, 1] < -0.55), "both": (0, 2, lambda: np.abs(Nn[:, 1]) > 0.5)}
    for view, classes, segs, half, riv in plan:
        a, b, ok = views[view]
        sel = np.nonzero(tx.any(*classes) & ok())[0]
        q = P[sel][:, [a, b]]
        # Stretch of the projection where the surface turns away.
        third = 3 - a - b
        lean = np.maximum(np.abs(Nn[sel, third]), 0.35)
        for (a0, b0), (a1, b1) in segs:
            d = np.array([a1 - a0, b1 - b0])
            L = np.linalg.norm(d)
            d = d / L
            r = q - (a0, b0)
            al = r @ d
            near = (al > -0.03) & (al < L + 0.03)
            ac = np.abs(r @ np.array([-d[1], d[0]]))
            near &= ac < 0.05
            i = np.nonzero(near)[0]
            if not len(i):
                continue
            g = sel[i]
            over = np.maximum(np.maximum(-al[i], al[i] - L), 0)
            # Distance along the surface, not the projection.
            grad = Nn[g][:, [a, b]] @ np.array([-d[1], d[0]])
            dist = np.hypot(ac[i] * np.sqrt(1 + (grad / lean[i]) ** 2), over)
            t = px[g]
            cov = np.clip((half + t * 0.5 - dist) / t, 0, 1) * np.minimum(1, 3.2 * half / t)
            line[g] = np.maximum(line[g], cov)
            if riv:
                pitch = 0.045
                e = np.hypot(dist - 0.020, (al[i] / pitch - np.round(al[i] / pitch)) * pitch)
                rv = np.clip((0.0028 + t * 0.5 - e) / t, 0, 1) * np.minimum(1, (0.0056 / t) ** 1.0) * (over <= 0)
                rivet[g] = np.maximum(rivet[g], rv)
    return line, rivet


def edge_lines(line, p, edge, own, w, px):
    """Adds the edges of moving panels and doors to `line`."""
    tri = p[own]
    for k in range(3):
        i = np.nonzero(edge[own, k])[0]
        a, b, c = tri[i, k], tri[i, (k + 1) % 3], tri[i, (k + 2) % 3]
        ab = b - a
        hgt = np.linalg.norm(np.cross(ab, c - a), axis=1) / np.maximum(np.linalg.norm(ab, axis=1), 1e-9)
        dist = np.maximum(w[i, (k + 2) % 3], 0) * hgt
        t = px[i]
        line[i] = np.maximum(line[i], np.clip((0.0030 + t * 0.5 - dist) / t, 0, 1) * np.minimum(1, 0.0070 / t))


def finish(m, tx, uniq, others, own, p, uv, n, skin, mask, px, col, rough, metal, H, size, preview, log, flush, sharp=False, sharp_orm=False, ao_samples=96):
    """Normals and occlusion, then the four pictures of the atlas. `sharp`
    keeps the normal map as large as the colours."""
    # --- Normal map -------------------------------------------------------
    dn = detail_normals(m, tx, own, p, uv, n, skin)
    hm = np.zeros((size, size), np.float32)
    hm[mask] = H
    hf = ak.bleed(hm[..., None], mask, 3)[..., 0]
    gx = (np.roll(hf, -1, 1) - np.roll(hf, 1, 1))[mask] / (2 * px)
    gy = (np.roll(hf, -1, 0) - np.roll(hf, 1, 0))[mask] / (2 * px)
    ts = dn + np.stack([-gx, gy, np.zeros(len(own))], 1) * 1.5
    ts /= np.linalg.norm(ts, axis=1, keepdims=True)
    log("normals written")

    # --- Occlusion --------------------------------------------------------
    import f16c_external as fx

    ao_size = 512 if preview else 1024
    rest = np.concatenate([fx.rest_points(m, q) for q in uniq])
    glassless = [(o, q.close) for o, q in zip(others, [q for q in m.pieces if q.source is not None]) if not q.glass]
    near = np.concatenate([np.full(len(q.p), q.close) for q in uniq])
    solid = [o for o, close in glassless if not close]
    samples = 24 if preview else ao_samples
    ao = ak.bake_ao(rest[~near], uv[~near], np.concatenate(solid), ao_size, samples, 1.6)
    if near.any():
        # Parts that only the High model shows must leave no shadow on the
        # skin, which every model shares.
        own_ao = ak.bake_ao(rest[near], uv[near], np.concatenate([rest[~near], *solid]), ao_size, samples, 1.6)
        ao = np.where(ak.rasterize(uv[near], ao_size)[0] >= 0, own_ao, ao)
    ao_full = np.asarray(Image.fromarray(ao).resize((size, size), Image.BILINEAR))
    occ = np.clip(ao_full[mask], 0, 1)
    # Moving parts must not carry shadows from one pose into another.
    free = np.concatenate([np.full(len(q.p), q.node.startswith(("flaperon", "lef", "stab", "rudder", "gear_door", "bay_"))) for q in uniq])[own]
    occ = np.where(free & skin, 0.75 + 0.25 * occ, occ)
    # `flush` is the least light on each texel.
    occ = np.maximum(occ, flush)
    log("occlusion baked")

    def full(v, default=None):
        img = np.zeros((size, size, v.shape[1]), np.float32)
        img[mask] = v
        return ak.bleed(img, mask, 12)

    def half(img, k):
        h = img.shape[0] // k
        return img.reshape(h, k, h, k, -1).mean((1, 3))

    k = size // (size // 2)
    alb = full(np.clip(col, 0, 1))
    orm = half(full(np.stack([occ, np.clip(rough, 0, 1), np.clip(metal, 0, 1)], 1)), 1 if sharp_orm else k)
    nm = half(full(ts.astype(np.float32)), 1 if sharp else k)
    nm /= np.linalg.norm(nm, axis=2, keepdims=True)
    # Potato has no occlusion or metal response, so both go into the colour.
    pot = half(full(np.clip(col * (0.30 + 0.70 * occ)[:, None] * (1 - 0.25 * metal)[:, None], 0, 1)), k)
    u8 = lambda a: np.round(np.clip(a, 0, 1) * 255).astype(np.uint8)  # noqa: E731
    return {"albedo": u8(linear_to_srgb(alb)), "orm": u8(orm), "normal": u8(nm * 0.5 + 0.5), "potato": u8(linear_to_srgb(pot))}


def camouflage(tx, col, rough, n4):
    """Today's greys. `liveries.py` also needs them, to take them off again."""
    Nn, N = tx.n, len(tx.p)
    _, y, z = tx.p.T
    wob = (n4 - 0.5) * 0.035
    fus = tx.any("fus")
    # Dark upper area: behind the canopy, down to the strake edge, to the tail.
    front = np.interp(y, [-0.2, 0.0, 0.62, 1.2], [3.55, 3.35, 2.95, 2.95])
    dark = step(-0.012, 0.012, front - z + wob) * step(-0.012, 0.012, z + 3.05 + 0.25 * (y - 0.3) + wob) * step(-0.012, 0.012, y - 0.005 + wob * 0.4)
    lo = step(-0.012, 0.012, -(y - (-0.03 + 0.0 * z)) + wob * 0.5)
    c = mix(mix(np.tile(lin(MID), (N, 1)), lin(DARK), dark), lin(LIGHT), lo * (Nn[:, 1] < 0.25))
    col[fus] = c[fus]
    for nm, up, dn in (("wing", DARK, LIGHT), ("stab", DARK, LIGHT)):
        s = tx.any(nm)
        # The colours meet just below the leading edge.
        t = (Nn[:, 1] < -0.02).astype(np.float32)
        col[s] = mix(np.tile(lin(up), (N, 1)), lin(dn), t)[s]
    s = tx.any("nac")
    col[s] = lin(LIGHT)
    s = tx.any("aft")
    col[s] = mix(np.tile(lin(MID), (N, 1)), lin(LIGHT), step(-0.02, 0.02, -(y + 0.38) + wob))[s]
    s = tx.any("fin")
    col[s] = lin(MID)
    # Radome: slightly darker, smoother, with lightning strips.
    rad = fus & (z > 6.62)
    col[rad] = lin((112, 117, 120))
    rough[rad] = 0.48


def paint(m, src, uniq, scale, size, others, preview, log, font):
    tx, own, w, px, mask, names, (p, n, uv, edge) = sample(uniq, scale, size)
    tpm = scale * size
    log(f"{len(own)} texels painted at {tpm:.0f} per metre")
    N = len(own)

    col, rough, metal, wear = base_colours(tx, names)
    H = np.zeros(N, np.float32)  # height in metres
    P, Nn = tx.p, tx.n
    noise = lambda f, seed=0: ak.value_noise(P * f, seed).astype(np.float32)  # noqa: E731
    n1, n4, n30 = noise(1.4, 1), noise(5.0, 2), noise(38.0, 3)

    x, y, z = P.T
    fus = tx.any("fus")
    camouflage(tx, col, rough, n4)

    # --- Panel lines and rivets ------------------------------------------
    line, rivet = panel_lines(tx, panel_plan(), px)
    edge_lines(line, p, edge, own, w, px)
    # Radome joint and lightning diverter strips.
    s = np.nonzero(fus)[0]
    d = np.abs(z[s] - 6.62)
    line[s] = np.maximum(line[s], np.clip((0.004 + px[s] * 0.5 - d) / px[s], 0, 1))
    H -= line * 0.0016
    H += rivet * 0.0005

    # --- Weathering ----------------------------------------------------
    skin = tx.any(*SKIN)
    tone = np.ones(N, np.float32)
    tone += skin * ((n1 - 0.5) * 0.16 + (n4 - 0.5) * 0.09 + (n30 - 0.5) * 0.05)
    # Per-bay tone so panels read as separate sheets.
    cell = np.stack([np.floor(P[:, 2] / 0.86 + 0.02), np.floor(np.abs(P[:, 0]) / 0.58), np.floor(P[:, 1] / 0.42)], 1)
    tone += skin * (ak.value_noise(cell * 1.0 + 0.001, 7).astype(np.float32) - 0.5) * 0.07
    # Touched-up patches of newer or faded paint.
    patch = np.stack([np.floor(P[:, 2] / 0.37 + 0.3), np.floor(np.abs(P[:, 0]) / 0.29 + 0.6), np.floor(P[:, 1] / 0.21) + 40 * (P[:, 0] > 0)], 1)
    pick = ak.value_noise(patch + 0.001, 71).astype(np.float32)
    tone += skin * ((pick > 0.93) * 0.10 - (pick < 0.07) * 0.09)
    # Streaks blown aft from the seams, and dirt along them.
    streak = ak.value_noise(P * (15.0, 15.0, 0.9), 11).astype(np.float32)
    grime = step(0.60, 0.95, streak) * 0.16 * (1 - np.abs(Nn[:, 2]))
    down = ak.value_noise(P * (9.0, 1.2, 9.0), 12).astype(np.float32)
    grime += step(0.62, 0.95, down) * 0.10 * tx.any("nac", "aft", "fus") * (np.abs(Nn[:, 0]) > 0.5)
    # Belly oil and hydraulic stains behind the gear bays.
    belly = tx.any("nac", "aft") * step(0.2, 0.8, -Nn[:, 1]) * step(0.0, 0.6, -0.9 - z) * step(-5.4, -2.0, z)
    grime += belly * (0.20 + 0.35 * step(0.5, 0.9, streak))
    # Gun gas behind the muzzle.
    gas = fus * step(0.10, 0.0, np.hypot((y - 0.29) * 0.8, 0) - 0.02 * (3.1 - z)) * (z < 3.1) * step(1.2, 3.0, z) * (x > 0.3)
    grime += gas * (0.42 + 0.30 * step(0.35, 0.8, streak)) * step(-0.02, 0.10, 0.17 - np.abs(y - 0.29) + 0.05 * (n4 - 0.5))
    # Heat and soot ahead of the nozzle.
    low = np.maximum(tx.any("aft", "fus", "aftpaint"), tx.any("fin") * step(0.62, 0.42, y))
    soot = low * step(-4.6, -5.45, z)
    grime += soot * (0.34 * (0.6 + 0.8 * n4) + 0.10 * step(0.3, 0.9, streak))
    # Aft of the last frame the skin is heat-browned metal.
    hot = np.maximum(tx.any("aft", "aftpaint"), tx.any("fin") * step(0.62, 0.42, y)) * step(-5.22, -5.30, z)
    col = mix(col, lin((92, 87, 80)), hot * 0.55)
    metal = np.maximum(metal, hot * 0.45)
    # Walkways beside the spine and on the wing roots.
    walk = (tx.any("wing") & (np.abs(x) < 1.95) & (Nn[:, 1] > 0.6) & (z < 0.55) & (z > -1.5)) | (fus & (np.abs(x) > 0.62) & (Nn[:, 1] > 0.6) & (z < 2.2) & (z > -1.5))
    rub = sum(ak.value_noise(P @ TURN * f, 21 + i).astype(np.float32) * w for i, (f, w) in enumerate(((7.0, 0.45), (17.0, 0.33), (41.0, 0.22))))
    scuff = walk * step(0.50, 0.72, rub)
    tone += scuff * 0.13 - walk * 0.05
    rough += walk * 0.10
    tone *= 1 - np.clip(grime, 0, 0.6) * skin
    # Chips on worn leading edges.
    lead = tx.any("wing", "stab", "fin", "ventral") & (Nn[:, 2] > 0.55)
    chip = lead * step(0.70, 0.80, ak.value_noise(P * 70.0, 31).astype(np.float32))
    col = mix(col, lin((168, 170, 170)), chip * 0.6)
    metal = np.maximum(metal, chip * 0.4)
    col *= tone[:, None]
    # Painted hardware: rubbed high spots and dirt.
    hard = ~skin & (wear > 0.15)
    dirt = step(0.52, 0.85, ak.value_noise(P * 17.0, 41).astype(np.float32))
    col *= (1 - hard * wear * dirt * 0.45)[:, None]
    rough = np.clip(rough + skin * (grime * 0.35 + (n4 - 0.5) * 0.10 + (n30 - 0.5) * 0.06), 0.06, 1)

    detail_parts(m, tx, col, rough, metal, H, px, n4, n30)
    cockpit(m, tx, col, rough)

    # --- Markings --------------------------------------------------------
    for d in source_decals(src, tpm) + stencils(font, tpm):
        d.apply(tx, col, rough)
    red = tx.any("fin") & (y > 2.80) & (y < 2.93) & (np.abs(Nn[:, 0]) > 0.5)
    band = np.nonzero(red & (col.sum(1) < 0.75))[0]
    keep = col[band].max(1) > 0.42
    col[band[~keep]] = lin((128, 30, 32)) * tone[band[~keep], None]
    # Formation-light strips.
    strips = np.zeros(N, bool)
    for cl, z0, z1, y0, y1 in (("fus", 5.02, 4.62, 0.055, 0.105), ("fin", -4.05, -4.35, 2.46, 2.51), ("aft", -3.55, -4.0, 0.02, 0.07), ("fus", -3.55, -4.0, 0.16, 0.21)):
        strips |= tx.any(cl) & (z < z0) & (z > z1) & (y > y0) & (y < y1) & (np.abs(Nn[:, 0]) > 0.4)
    col[strips] = lin((160, 168, 136))
    rough[strips] = 0.35
    # Lines and rivets go over the markings.
    seam = skin * line
    col *= (1 - 0.66 * seam)[:, None]
    col *= (1 - 0.24 * rivet * skin)[:, None]
    rough = np.clip(rough + 0.2 * seam, 0.06, 1)
    log("colour painted")

    flush = 0.82 * (tx.any("fus", "aft") & (z < -3.2) & (Nn[:, 1] > -0.2))
    # The rear shells cross at a grazing angle; no crevice shadow along that line.
    return finish(m, tx, uniq, others, own, p, uv, n, skin, mask, px, col, rough, metal, H, size, preview, log, flush)


def polar(P, c, axis):
    """Radius and angle about an axis through c along x, y or z."""
    a, b = [(1, 2), (0, 2), (0, 1)][axis]
    return np.hypot(P[:, a] - c[a], P[:, b] - c[b]), np.arctan2(P[:, a] - c[a], P[:, b] - c[b])


def detail_parts(m, tx, col, rough, metal, H, px, n4, n30):
    P, N = tx.p, tx.n
    x, y, z = P.T
    # Tyres: sidewall ring and lettering-like marks; hubs: lightening holes.
    for c, r in (((0, -1.695, 3.334), 0.225), ((1.18, -1.570, -0.651), 0.35)):
        near = np.linalg.norm(P - c, axis=1) < r * 1.3
        rr, an = polar(P, c, 0)
        s = tx.any("tyre") & near
        col[s] *= (0.85 + 0.5 * n30[s] * (rr[s] > r * 0.96) + 0.25 * n4[s])[:, None]
        ring = s & (np.abs(rr / r - 0.90) < 0.012)
        col[ring] *= 1.5
        marks = s & (np.abs(rr / r - 0.78) < 0.045) & (np.sin(an * 2) > 0.55) & (np.sin(an * 46) > 0.1)
        col[marks] = ak_lin((92, 92, 92))
        s = tx.any("hub") & near
        n = 9
        ph = (an / (2 * math.pi) * n) % 1 - 0.5
        hole = s & (np.hypot((rr / r - 0.385) / 0.075, ph * 2 * math.pi / n * 0.385 / 0.055) < 1)
        col[hole] = ak_lin((22, 22, 23))
        rough[hole] = 0.9
        bolt = s & (np.hypot((rr / r - 0.52) * r, (((an / (2 * math.pi) * 18) % 1) - 0.5) * 2 * math.pi / 18 * rr) < 0.007)
        col[bolt] = ak_lin((120, 122, 124))
        metal[bolt] = 0.8
        H[bolt] += 0.002
        dust = s & (N[:, 0] > 0.3)
        col[dust] *= (1 - 0.30 * n4[dust])[:, None]
    # Doors and speed brakes: stiffener grid pressed into the inner face.
    s = tx.any("door_in", "brake_in")
    gz, gx = np.abs((z / 0.23) % 1 - 0.5) * 0.23, np.abs(((np.abs(x) + np.abs(y) * 0.6) / 0.17) % 1 - 0.5) * 0.17
    rib = step(0.018, 0.010, np.minimum(gz, gx)) * s
    H += rib * 0.006
    col *= (1 - 0.10 * s * (1 - rib))[:, None]
    # Duct: seams and soot.
    s = tx.any("duct")
    seam = s & (np.abs((z / 0.62) % 1 - 0.5) * 0.62 < px * 0.8)
    col[seam] *= 0.6
    col[s] *= (0.90 - 0.45 * step(2.6, -1.0, z[s]))[:, None]
    # Compressor face: blades as dark gaps between lit vanes.
    c = (0, -0.18, 0)
    rr, an = polar(P, c, 2)
    s = tx.any("fan")
    b = (an / (2 * math.pi) * 28 + rr * 1.6) % 1
    col[s] *= (0.10 + 0.85 * b[s] ** 1.5)[:, None]
    H[s] += (b[s] * 0.02).astype(np.float32)
    c = (0, -0.225, 0)
    rr, an = polar(P, c, 2)
    s = tx.any("turbine")
    b = (an / (2 * math.pi) * 40) % 1
    col[s] *= (0.25 + 0.75 * b[s])[:, None]
    # Nozzle: straw to blue heat tint towards the lip, soot inside.
    s = tx.any("petal")
    t = np.clip((-5.47 - z) / 0.56, 0, 1)
    u = np.clip(t + 0.22 * (n4 - 0.5), 0, 1)
    stops = (0.0, 0.30, 0.55, 0.75, 1.0)
    tint = np.stack([np.interp(u, stops, c) for c in ((1.0, 1.14, 1.02, 0.74, 0.80), (1.0, 1.02, 0.84, 0.78, 0.76), (1.0, 0.80, 0.82, 1.06, 0.72))], 1)
    col[s] = (col * tint * (1.18 - 0.30 * t[:, None]) * (0.84 + 0.32 * n30[:, None]))[s]
    s = tx.any("petal_in", "liner")
    ringy = np.abs((z / 0.055) % 1 - 0.5) * 0.055
    H[s] += (step(0.012, 0.0, ringy)[s] * 0.002).astype(np.float32)
    col[s] *= ((0.75 + 0.5 * n4[s]) * (0.45 + 0.75 * step(0.016, 0.004, ringy[s])))[:, None]
    # The liner darkens with soot towards the flameholder.
    s = tx.any("liner")
    col[s] *= (0.35 + 0.65 * np.clip((-4.2 - z[s]) / 1.2, 0, 1))[:, None]
    pale = tx.any("petal_in") * step(0.55, 0.9, n4)
    col += (pale * 0.05)[:, None]
    # Missile: coloured bands and rocket-motor markings.
    s = tx.any("msl")
    rr, _ = polar(P, (4.815, -0.110, 0), 2)
    body = s & (rr < 0.068)
    for zz, wd, cc in ((-0.62, 0.025, (170, 130, 40)), (-0.80, 0.025, (120, 60, 36)), (-1.72, 0.010, (70, 72, 74)), (-0.18, 0.008, (60, 62, 64))):
        col[body & (np.abs(z - zz) < wd)] = ak_lin(cc)
    # Launcher and pod fasteners.
    s = tx.any("rail", "white", "bay")
    f = np.hypot(((z / 0.12) % 1 - 0.5) * 0.12, ((y / 0.06) % 1 - 0.5) * 0.06) < 0.004
    col[s & f] *= 0.7
    # Pilot: visor glint band, helmet edge roll, survival-vest pockets.
    s = tx.any("vest")
    pocket = np.maximum(np.abs(((x + 0.045) / 0.09) % 1 - 0.5), np.abs((y / 0.10) % 1 - 0.5))
    H[s] += (step(0.46, 0.40, pocket)[s] * 0.006).astype(np.float32)
    col[s] *= (0.75 + 0.3 * step(0.47, 0.43, pocket[s]))[:, None]
    s = tx.any("suit", "glove", "vest")
    col[s] *= (0.80 + 0.40 * n4[s])[:, None]
    s = tx.any("hose")
    col[s] *= (0.75 + 0.35 * (np.sin((y[s] + z[s] * 0.4) * 420) > 0))[:, None]
    # Pitot: black tip and bands on the probe.
    s = tx.any("probe") & (z > 8.44)
    col[s] = ak_lin((60, 60, 62))


ak_lin = lin


def cockpit(m, tx, col, rough):
    """Copies the first-person cockpit's own baked colour onto the light copy."""
    sel = np.nonzero(tx.any("cockpit"))[0]
    if len(sel):
        col[sel] = ak.parallel(lambda a, b: cockpit_colours(m, tx, col, sel[a:b]), len(sel))


def cockpit_colours(m, tx, col, sel):
    dark = lin((14, 16, 17))
    for i in sel:
        q = tx.p[i]
        hit = m.ck_tree.ray_cast(Vector(q + tx.n[i] * 0.03), Vector(-tx.n[i]), 0.05)
        t = hit[2]
        if t is None:
            t = m.ck_tree.find_nearest(Vector(q), 0.08)[2]
        if t is None:
            col[i] = dark
            continue
        im = m.ck_hi.mat[t]
        if im < 0:
            col[i] = lin((18, 40, 26))
            continue
        w = ak.barycentric(m.ck_hi.p[t], q)
        u, v = w @ m.ck_hi.uv[t]
        a = m.ck_img[im]
        h, wd = a.shape[:2]
        col[i] = lin(a[int(v % 1 * h) % h, int(u % 1 * wd) % wd] * 255)
    return col[sel]


def detail_normals(m, tx, own, p, uv, n, skin):
    """The detailed source surface's normal in each texel's tangent frame."""
    e1, e2 = p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]
    d1, d2 = uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]
    det = d1[:, 0] * d2[:, 1] - d1[:, 1] * d2[:, 0]
    det = np.where(np.abs(det) < 1e-14, 1e-14, det)[:, None]
    T = (e1 * d2[:, 1:2] - e2 * d1[:, 1:2]) / det
    B = (e2 * d1[:, 0:1] - e1 * d2[:, 0:1]) / det
    out = np.zeros((len(own), 3))
    out[:, 2] = 1
    sel = np.nonzero(tx.any(*PAINTED))[0]
    hi = m.field.lookup(tx.p[sel], tx.n[sel], 0.03)
    ok = np.linalg.norm(hi, axis=1) > 0.5
    # Only small corrections are detail; large ones are neighbouring parts.
    ok &= np.einsum("ij,ij->i", hi, tx.n[sel]) > 0.86
    g, hi = sel[ok], hi[ok]
    nn = tx.n[g]
    t, b = T[own[g]], B[own[g]]
    t = t - nn * np.einsum("ij,ij->i", t, nn)[:, None]
    b = b - nn * np.einsum("ij,ij->i", b, nn)[:, None]
    t /= np.maximum(np.linalg.norm(t, axis=1, keepdims=True), 1e-12)
    b /= np.maximum(np.linalg.norm(b, axis=1, keepdims=True), 1e-12)
    q = np.einsum("ij,ij->i", hi, nn)
    out[g, 0] = np.einsum("ij,ij->i", hi, t) / q
    out[g, 1] = -np.einsum("ij,ij->i", hi, b) / q
    return out
