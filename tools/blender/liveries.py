"""Paints the liveries of the jets. Needs numpy and Pillow, not Blender.

    python3 tools/blender/liveries.py --jet f16c            # every livery, both tiers
    python3 tools/blender/liveries.py --jet f15c --only black --out .scratch/f15c

It starts from the shipped lod0 model, not from its source. The mesh and its
texture coordinates say where on the airframe each texel lies, and the paint
scripts say which grey was put there. Today's picture divided by that grey is
the wear, dirt, panel lines and rivets alone. New paint is multiplied by it.
Texture coordinates never change, so one mesh serves every livery.

Pictures go to data/aircraft/<id>/liveries/<livery>_<tier>.png. Tyres, bays,
nozzles, crew and weapons keep today's colours.
"""

from __future__ import annotations

import argparse
import io
import os
import sys
import types
from collections import namedtuple

import numpy as np
from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.join(HERE, "..", "..")
sys.path.insert(0, HERE)
try:
    import bpy  # noqa: F401
except ImportError:
    # The paint helpers share modules with mesh helpers that need Blender.
    # None of those is called here.
    for name in ("bpy", "bmesh", "mathutils", "mathutils.bvhtree", "mathutils.geometry"):
        sys.modules[name] = types.ModuleType(name)
    sys.modules["mathutils"].Vector = sys.modules["mathutils"].Matrix = None
    sys.modules["mathutils.bvhtree"].BVHTree = None
    sys.modules["mathutils.geometry"].tessellate_polygon = None

import airframe_kit as ak  # noqa: E402
import f16c_paint as fp  # noqa: E402
import stealth_jets_paint as sp  # noqa: E402
import tejas_paint as ep  # noqa: E402
import twin_jets_paint as tp  # noqa: E402
from cockpit_kit import linear_to_srgb  # noqa: E402
from f16c_paint import lin, mix, step  # noqa: E402

FONT = os.path.join(ROOT, "data", "fonts", "src", "B612-Bold.ttf")
L, R, UP, DN = (0, 1), (0, -1), (1, 1), (1, -1)
BARE, CHIP = (96, 91, 84), (168, 170, 170)  # as in the paint scripts
AMBER, RED = (200, 168, 40), (165, 36, 32)


# --------------------------------------------------------------------------
# The jets
# --------------------------------------------------------------------------
class Jet:
    """What the painter must know about one jet. Lengths in metres from the CG:
    x to port, y up, z forward."""

    cg = np.zeros(3)
    plates = ()  # hardware names that near the tail are dirty skin
    side_line = 0.05  # height of the display scheme's side line over `belly_y`
    fin_w = 0.62  # half-width around `fin_x` that counts as vertical fin
    skins = ("fus", "wing", "fin")  # surface names whose greys `old_grey` knows
    small = ()  # surfaces of small parts, whose greys are too close to the skin's to tell apart
    stained = False  # whether skin is also looked for under heat stain and shade
    swatch_z = None  # small parts take their colour from one swatch each, at this height on the axis

    def at(self, p):
        return np.asarray(p, float) - self.cg

    def emblem(self, size, colour):
        """The national marking and its pixels per metre."""
        return tp.star(size, colour), 700

    def is_nozzle(self, centre):
        """Whether a chart around this point is bare metal of a nozzle."""
        return False


class F16(Jet):
    name, code_colour = "f16c", (120, 26, 30)
    skins = ("fus", "aft", "nac", "wing", "fin", "stab", "tank", "pod", "tankfin", "rail", "antenna", "aftpaint", "ventral")
    plates = ("fan", "probe")
    nose, tail, radome, half = 8.4, -5.9, 6.62, 4.6
    fin_y, fin_z, fin_top, fin_x = 0.98, -2.4, 3.05, 0.0
    wing_x, belly_y, side_line = 1.25, -0.05, -0.32  # below the star
    # Where the code and its number sit on the fin, and the badge on the body: z, y.
    code, number, badge = (-4.72, 2.02), (-4.62, 1.52), (2.35, -0.52)
    code_h = 0.40
    star_side, star_wing = (-2.95, 0.10, 0.34), (3.05, -0.90, 0.52)

    def old_grey(self, tx, col, rough, n4):
        fp.camouflage(tx, col, rough, n4)

    def panels(self):
        return fp.panel_plan()

    def hot(self, tx, n4):
        _, y, z = tx.p.T
        return tx.any("aft", "aftpaint") * step(-5.22, -5.30, z) * 0.55, (92, 87, 80)

    def old_marks(self, font, tpm):
        boxes = [(d.axes, d.lo, d.hi, d.facing) for d in fp.stencils(font, tpm)]
        for f in (L, R):
            boxes += [((2, 1), (-6.6, 1.02), (-2.6, 3.1), f), ((2, 1), (1.6, -0.76), (3.0, -0.36), f), ((2, 1), (-3.5, -0.14), (-2.4, 0.34), f)]
        for f in (UP, DN):
            boxes += [((0, 2), (s * 3.05 - 0.6, -1.4), (s * 3.05 + 0.6, -0.4), f) for s in (1, -1)]
        return boxes

    def lamps(self, tx):
        """Formation-light strips, which stay."""
        _, y, z = tx.p.T
        out = np.zeros(len(y), bool)
        for z0, z1, y0, y1 in ((5.02, 4.62, 0.055, 0.105), (-4.05, -4.35, 2.46, 2.51), (-3.55, -4.0, 0.16, 0.21)):
            out |= (z < z0 + 0.02) & (z > z1 - 0.02) & (y > y0 - 0.02) & (y < y1 + 0.02) & (np.abs(tx.n[:, 0]) > 0.35)
        return out

    def stencils(self, t, ink, pale):
        for f, sx in ((L, 1), (R, -1)):
            t.text("RESCUE", (0, 0.36, 4.78), 0.055, f, ("body",), AMBER)
            arrow = Image.new("RGBA", (300, 110), (0, 0, 0, 0))
            ImageDraw.Draw(arrow).polygon([(0, 55), (90, 5), (90, 35), (298, 35), (298, 75), (90, 75), (90, 105)], fill=(*AMBER, 255))
            t.image(arrow if sx > 0 else arrow.transpose(Image.FLIP_LEFT_RIGHT), (0, 0.27, 4.78), 1200, f, ("body",))
            t.image(seat_triangle(), (0, 0.33, 4.30), 1100, f, ("body",))
            t.text("DANGER\nJET INTAKE", (0, -0.52, 3.72), 0.050, f, ("body",), RED, box=RED)
            t.text("NO STEP", (0, -0.27, -4.2), 0.040, f, ("body",), ink)
            t.text("FUEL VENT", (0, -0.62, -2.6), 0.034, f, ("body",), ink)
            t.text("JACK PAD", (0, -0.70, 1.05), 0.034, f, ("body",), ink)
            t.text("GROUND\nHERE", (0, -0.45, 1.9), 0.034, f, ("body",), ink)
            for x, z in ((1.85, -1.42), (2.9, -1.62), (3.9, -1.9)):
                t.text("NO STEP", (sx * x, 0, z), 0.050, UP, ("wing",), pale)
            t.text("TIE DOWN", (sx * 0.45, 0, 1.4), 0.036, DN, ("body",), ink)
        t.text("DANGER  ARRESTING HOOK", (0, 0, -4.0), 0.040, DN, ("body",), RED, angle=90)
        t.text("AIR REFUELING", (0, 0, -0.95), 0.050, UP, ("body",), pale)
        return (0, 0.10, 2.35), 0.085, "U.S. AIR FORCE"


class Twin(Jet):
    """A jet painted by `twin_jets_paint.py`."""

    def __init__(self):
        self.radome = self.at((0, 0, self.radome_z))[2]
        self.d = dict(nozzles=self.nozzles)

    def old_grey(self, tx, col, rough, n4):
        tp.camouflage(self, tx, col, rough)

    def panels(self):
        return tp.panels(self)

    def hot(self, tx, n4):
        x, y, z = tx.p.T
        c = self.at(self.nozzles[0])
        near = step(1.15, 0.85, np.hypot(np.abs(x) - c[0], y - c[1]))
        return tx.any("fus", "nac") * near * step(c[2] + 2.4, c[2] + 2.2, z) * 0.60, BARE

    def is_nozzle(self, centre):
        c = self.at(self.nozzles[0])
        return np.hypot(abs(centre[0]) - c[0], centre[1] - c[1]) < 0.75 and centre[2] < c[2] + 1.35

    def old_marks(self, font, tpm):
        self.font = font  # `tp.markings` asks the jet for it
        return [(d.axes, d.lo, d.hi, d.facing) for d in tp.markings(self, tpm)]

    def lamps(self, tx):
        return np.zeros(len(tx.p), bool)


class F15(Twin):
    name = "f15c"
    cg = np.array([0, 2.30, -1.42])
    nozzles, radome_z = [(0.675, 2.28, -8.37)], 7.72
    nose, tail, half = 10.4, -7.6, 6.5
    fin_y, fin_z, fin_top, fin_x = 0.62, -3.7, 3.4, 1.7
    wing_x, belly_y = 2.0, -0.15
    code, number, badge = (-5.62, 1.86), (-5.72, 1.26), (5.47, -0.18)
    code_h = 0.46
    star_side, star_wing = (6.47, -0.18, 0.46), (4.75, -2.13, 0.72)

    def stencils(self, t, ink, pale):
        g = self.at
        for f, sx in ((L, 1), (R, -1)):
            t.text("RESCUE", g((0, 2.62, 4.55)), 0.055, f, ("body",), AMBER)
            t.text("DANGER\nJET INTAKE", g((0, 1.85, 4.25)), 0.045, f, ("body",), RED, box=RED)
            t.text("NO STEP", g((sx * 3.4, 0, -4.25)), 0.055, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 5.0, 0, -4.85)), 0.055, UP, ("wing",), pale)
            t.image(seat_triangle(), g((0, 2.50, 3.95)), 1100, f, ("body",))
        return g((0, 2.46, 5.70)), 0.10, "U.S. AIR FORCE"


class F18(Twin):
    name = "fa18c"
    skins = ("fus", "nac", "wing", "fin")
    cg = np.array([0, 2.05, -1.74])
    nozzles, radome_z = [(0.47, 1.94, -8.02)], 6.85
    nose, tail, half = 10.4, -6.8, 5.7
    fin_y, fin_z, fin_top, fin_x = 0.62, -0.9, 2.65, 1.3
    wing_x, belly_y = 1.62, -0.10
    code, number, badge = (-3.30, 1.72), (-3.12, 1.18), (1.79, -0.13)
    code_h = 0.40
    star_side, star_wing = (2.79, -0.13, 0.42), (4.35, -0.61, 0.55)

    def stencils(self, t, ink, pale):
        g = self.at
        for f, sx in ((L, 1), (R, -1)):
            t.text("RESCUE", g((0, 2.32, 3.95)), 0.050, f, ("body",), AMBER)
            t.text("DANGER\nJET INTAKE", g((0, 1.70, -0.55)), 0.040, f, ("body",), RED, box=RED)
            t.text("NO STEP", g((sx * 3.0, 0, -2.75)), 0.050, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 4.6, 0, -3.05)), 0.050, UP, ("wing",), pale)
            t.image(seat_triangle(), g((0, 2.36, 2.75)), 1100, f, ("body",))
        return g((0, 1.72, -4.05)), 0.26, "NAVY"


class Stealth(Twin):
    """A jet painted by `stealth_jets_paint.py`."""

    skins = ("fus", "nac", "wing", "fin", "stab")
    # The build script lists the bolted panels here. Without them their bolts
    # count as wear, which every livery keeps.
    bolted = ()
    small = ("flapmetal", "flaptile", "strip", "slat", "hydraulic", "bolt", "seam")
    swatch_z = -1.0  # `SWATCH_Z` of stealth_jets_detail.py

    def old_grey(self, tx, col, rough, n4):
        sp.camouflage(self, tx, col, rough)

    def panels(self):
        return sp.panels(self)

    def old_marks(self, font, tpm):
        self.font = font
        return [(d.axes, d.lo, d.hi, d.facing) for d in sp.markings(self, tpm)]

    def is_aft_belly(self, name, centre, count):
        """Dark underside skin behind the cockpit that can match dark hardware."""
        return (
            name in ("cockpit", "probe", "innards")
            and count > 1000
            and centre[1] < -0.15
            and centre[2] < 2.5
            and not self.is_nozzle(centre)
        )


class F22(Stealth):
    name = "f22a"
    stained = True  # access panels on the back, tail booms, the sting between the nozzles
    cg = np.array([0.0, 2.05, -1.53])
    nozzles, radome_z = [(0.665, 1.85, -7.45)], 8.05
    nose, tail, half = 11.0, -7.94, 6.78
    fin_y, fin_z, fin_top, fin_x, fin_w = 0.55, -2.2, 3.00, 2.10, 0.95
    wing_x, belly_y, side_line = 2.15, -0.35, 0.25
    code, number, badge = (-3.82, 1.57), (-3.92, 1.05), (5.58, -0.10)
    code_h = 0.44
    star_side, star_wing = (6.35, -0.04, 0.40), (4.35, -1.02, 0.62)

    def lamps(self, tx):
        _, y, z = tx.p.T
        g, cy = self.cg[2], self.cg[1]
        return ((np.abs(z - (6.0 - g)) < 0.32) & (np.abs(y - (2.02 - cy)) < 0.045) & (np.abs(tx.n[:, 0]) > 0.35)) | (
            (y > self.fin_y) & (np.abs(y - (4.40 - cy)) < 0.26) & (np.abs(z - (-5.42 - g) + 0.45 * (y - (4.40 - cy))) < 0.045)
        )

    def stencils(self, t, ink, pale):
        g = self.at
        for f, sx in ((L, 1), (R, -1)):
            t.text("RESCUE", g((0, 2.50, 5.35)), 0.050, f, ("body",), AMBER)
            t.text("NO STEP", g((sx * 3.4, 0, -3.65)), 0.050, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 5.0, 0, -3.95)), 0.050, UP, ("wing",), pale)
            t.image(seat_triangle(), g((0, 2.42, 4.85)), 1300, f, ("body",))
        return g((0, 2.12, 6.55)), 0.09, "U.S. AIR FORCE"


class F35(Stealth):
    name = "f35a"
    cg = np.array([0.0, 1.95, -0.85])
    nozzles, radome_z = [(0.0, 1.80, -6.36)], 6.95
    nose, tail, half = 8.67, -6.97, 5.35
    fin_y, fin_z, fin_top, fin_x, fin_w = 0.56, -2.8, 2.40, 1.80, 0.85
    wing_x, belly_y, side_line = 1.90, -0.25, 0.20
    code, number, badge = (-4.60, 1.56), (-4.68, 1.12), (4.80, -0.17)
    code_h = 0.36
    star_side, star_wing = (5.80, -0.25, 0.34), (3.75, -1.50, 0.46)

    def lamps(self, tx):
        _, y, z = tx.p.T
        g, cy = self.cg[2], self.cg[1]
        return ((np.abs(z - (5.55 - g)) < 0.26) & (np.abs(y - (1.94 - cy)) < 0.038) & (np.abs(tx.n[:, 0]) > 0.35)) | (
            (y > self.fin_y) & (np.abs(y - (3.95 - cy)) < 0.19) & (np.abs(z - (-6.00 - g) + 0.75 * (y - (3.95 - cy))) < 0.040)
        )

    def stencils(self, t, ink, pale):
        g = self.at
        for f, sx in ((L, 1), (R, -1)):
            t.text("RESCUE", g((0, 2.06, 4.85)), 0.045, f, ("body",), AMBER)
            t.text("NO STEP", g((sx * 2.9, 0, -2.75)), 0.045, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 4.0, 0, -2.95)), 0.045, UP, ("wing",), pale)
            t.image(seat_triangle(), g((0, 2.02, 4.35)), 1300, f, ("body",))
        return g((0, 1.86, 5.95)), 0.07, "U.S. AIR FORCE"


class Tejas(Twin):
    """A jet painted by `tejas_paint.py`, with India's markings."""

    name = "tejas"
    skins = ("fus", "nac", "wing", "fin")
    cg = np.array([0.0, 1.62, -1.22])
    nozzles, radome_z = [(0.0, 1.63, -6.60)], ep.RADOME["tejas"]
    nose, tail, half = 7.9, -5.6, 4.1
    fin_y, fin_z, fin_top, fin_x, fin_w = 0.85, -1.9, 2.70, 0.0, 0.30
    wing_x, belly_y, side_line = 1.0, -0.15, 0.05
    code, number, badge = None, None, (0.55, 0.28)
    star_side, star_wing = (4.24, 0.20, 0.30), (3.05, -1.80, 0.42)
    # Invented, like the serial of the standard paint.
    serials = {"aggressor": "LA-5161", "display": "LA-5107", "leader": "LA-5101", "black": "LA-5113"}

    def old_grey(self, tx, col, rough, n4):
        ep.camouflage(self, tx, col, rough)

    def panels(self):
        return ep.panels(self)

    def old_marks(self, font, tpm):
        self.font = font
        return [(d.axes, d.lo, d.hi, d.facing) for d in ep.markings(self, tpm)]

    def emblem(self, size, colour):
        return ep.roundel(size), 900

    def stencils(self, t, ink, pale):
        g = self.at
        for f, sx in ((L, 1), (R, -1)):
            t.text("RESCUE", g((0, 1.56, 3.08)), 0.050, f, ("body",), AMBER)
            t.text("NO STEP", g((sx * 2.3, 0, -3.62)), 0.060, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 3.3, 0, -3.74)), 0.060, UP, ("wing",), pale)
            t.image(seat_triangle(), g((0, 1.85, 2.66)), 1000, f, ("body",))
        return g((0, 1.86, 3.78)), 0.10, "TEJAS"


JETS = {j.name: j for j in (F16(), F15(), F18(), F22(), F35(), Tejas())}


# --------------------------------------------------------------------------
# Pictures laid on the paint
# --------------------------------------------------------------------------
def seat_triangle():
    im = Image.new("RGBA", (190, 170), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.polygon([(2, 2), (188, 2), (95, 168)], fill=(170, 34, 30, 255))
    d.polygon([(42, 24), (148, 24), (95, 118)], fill=(226, 226, 222, 255))
    return im


def badge(kind, main, second):
    """Invented squadron badges, 0.36 m across at 1000 px/m."""
    im = Image.new("RGBA", (720, 720), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    a, b = (*main, 255), (*second, 255)
    if kind == "peaks":  # two summits in a diamond
        d.polygon([(360, 10), (710, 360), (360, 710), (10, 360)], fill=b)
        d.polygon([(360, 60), (660, 360), (360, 660), (60, 360)], fill=a)
        d.polygon([(150, 430), (290, 230), (375, 350), (440, 280), (570, 430)], fill=b)
    elif kind == "comet":  # a ball with three tails
        d.ellipse((10, 10, 710, 710), fill=b)
        d.ellipse((50, 50, 670, 670), fill=a)
        for k, w in ((-90, 26), (0, 40), (90, 26)):
            d.polygon([(470, 300 + k), (470, 300 + k + w), (130, 470 + k)], fill=b)
        d.ellipse((400, 210, 560, 370), fill=b)
    else:  # "owl": a crescent over a chevron
        d.ellipse((10, 10, 710, 710), fill=b)
        d.ellipse((50, 50, 670, 670), fill=a)
        d.ellipse((190, 110, 530, 450), fill=b)
        d.ellipse((260, 80, 590, 410), fill=a)
        d.polygon([(150, 450), (360, 580), (570, 450), (570, 510), (360, 640), (150, 510)], fill=b)
    return im.resize((360, 360), Image.LANCZOS)


# --------------------------------------------------------------------------
# The liveries
# --------------------------------------------------------------------------
# `wear`: strength of today's dirt and tone (1 = as today). `seam`: brightness
# of a panel line on the paint. `star`, `ink`, `pale`: markings, lettering and
# lettering on top of the wing.
Look = namedtuple("Look", "paint wear seam star ink pale code number badge title")


def sides(tx):
    """Places with left and right folded together away from the middle, because
    flaps, tailplanes and rudders share their texels between both sides."""
    x, y, z = tx.p.T
    odd = np.clip(x / 0.5, -1, 1) * (1 - step(0.45, 1.05, np.abs(x)))
    return np.stack([np.abs(x), y, z + 0.9 * odd], 1)


def soft(jet, tx, scale, seeds):
    q = sides(tx) @ fp.TURN * scale
    a = ak.value_noise(q + (3.7, 1.3, 8.1), seeds) + 0.22 * ak.value_noise(q * 2.7, seeds + 1)
    b = ak.value_noise(q * 0.9 + (11.2, 5.4, 2.6), seeds + 2) + 0.22 * ak.value_noise(q * 2.9, seeds + 3)
    return a.astype(np.float32), b.astype(np.float32)


def splinter(jet, tx, seed, cell, tones):
    """Straight-edged patches: each takes the tone of the nearest of scattered
    points."""
    rng = np.random.default_rng(seed)
    q = sides(tx)
    lo, hi = np.array([-0.4, -1.6, jet.tail - 2.5]), np.array([jet.half + 0.4, jet.fin_top + 0.4, jet.nose + 2.0])
    n = np.maximum(((hi - lo) / cell).round().astype(int), 1)
    grid = np.stack(np.meshgrid(*[np.arange(k) for k in n], indexing="ij"), -1).reshape(-1, 3)
    seeds = lo + (grid + 0.5 + rng.uniform(-0.42, 0.42, grid.shape)) * (hi - lo) / n
    tone = (grid @ (1, 2, 1) + rng.integers(0, 2, len(grid))) % 3
    # Height counts less, so a patch runs over the edge of the wing.
    k = np.array([1.0, 0.55, 0.8])
    # The nearest point, and the nearest of another tone.
    d = np.stack([(((q - p) * k) ** 2).sum(1) for p in seeds], 1).astype(np.float32)
    row = np.arange(len(q))
    first = d.argmin(1)
    near = d[row, first]
    d[tone[first][:, None] == tone[None, :]] = np.inf
    other = d.argmin(1)
    gap = np.linalg.norm((seeds[first] - seeds[other]) * k, axis=1)
    edge = (d[row, other] - near) / (2 * gap)
    tones = np.stack([lin(t) for t in tones])
    return mix(tones[tone[other]], tones[tone[first]], step(-tx.edge, tx.edge, edge))


def aggressor(jet, tx, grey, z):
    x, y, _ = tx.p.T
    n = tx.n
    if jet.name == "fa18c":  # desert
        light, mid, dark, below = (186, 164, 128), (150, 120, 86), (104, 84, 66), (170, 164, 150)
    elif jet.name == "f22a":  # arctic blue-slate splinter
        light, mid, dark, below = (176, 186, 194), (98, 120, 144), (46, 56, 70), (168, 174, 180)
    elif jet.name == "f35a":  # timber-stone splinter
        light, mid, dark, below = (164, 158, 136), (108, 114, 96), (58, 64, 58), (154, 156, 148)
    elif jet.name == "tejas":  # green and earth
        light, mid, dark, below = (150, 142, 112), (92, 106, 78), (84, 66, 50), (152, 162, 168)
    else:
        light, mid, dark, below = (142, 158, 172), (92, 116, 140), (54, 70, 90), (150, 160, 168)
    if jet.name in ("f15c", "f22a", "f35a"):
        seed = {"f15c": 11, "f22a": 23, "f35a": 37}[jet.name]
        cell = {"f15c": 2.3, "f22a": 2.2, "f35a": 1.9}[jet.name]
        col = splinter(jet, tx, seed, cell, (light, mid, dark))
    else:
        a, b = soft(jet, tx, 0.72, 61)
        col = mix(np.tile(lin(light), (len(x), 1)), lin(mid), step(0.585, 0.605, a))
        col = mix(col, lin(dark), step(0.665, 0.685, b))
    wob = (ak.value_noise(tx.p * 1.6, 5).astype(np.float32) - 0.5) * 0.12
    flat = tx.any("wing", "stab")
    low = np.where(flat, n[:, 1] < -0.02, step(-0.05, 0.05, jet.belly_y - 0.18 - y + wob) * (n[:, 1] < 0.4))
    col = mix(col, lin(below), low * ~tx.any("fin"))
    return mix(col, lin((60, 64, 68)), tx.any("body") & (z > jet.radome))


def bands(v, edges, colours, w):
    """Colour by the value `v`, changing at each of `edges` over 2 `w`."""
    out = np.tile(lin(colours[0]), (len(v), 1))
    for e, c in zip(edges, colours[1:]):
        out = mix(out, lin(c), step(e - w, e + w, v))
    return out


IVORY, ORANGE, TEAL = (222, 219, 206), (214, 84, 24), (14, 78, 88)


def display(jet, tx, grey, z):
    x, y, _ = tx.p.T
    ax, n, w = np.abs(x), tx.n, tx.edge
    # Above: ivory, with orange wings beyond a swept teal and ivory line.
    sweep = ax + 0.42 * (z - jet.star_wing[1])
    s0 = 0.50 * jet.half
    wing = bands(sweep, [s0, s0 + 0.30, s0 + 0.46], [IVORY, TEAL, IVORY, ORANGE], w)
    # The body: a dart of orange along the back, outlined in teal.
    dart = ax - 0.10 - 0.040 * np.clip(jet.radome - z, 0, None)
    top = bands(dart, [0.0, 0.07], [ORANGE, TEAL, IVORY], w)
    # The sides: teal below a line that rises towards the tail.
    rise = y - jet.belly_y - jet.side_line - 0.035 * (2.0 - z)
    side = bands(rise, [0.0, 0.10, 0.17], [TEAL, IVORY, ORANGE, IVORY], w)
    col = mix(side, top, step(0.435, 0.465, n[:, 1]))
    nose = z - jet.radome + 0.25 * (y - jet.belly_y)
    col = np.where(tx.any("body")[:, None], mix(col, bands(nose, [0.0, 0.10], [IVORY, TEAL, ORANGE], w), step(-0.12 - w, -0.12 + w, nose)), col)
    col = np.where(tx.any("wing", "stab")[:, None], wing, col)
    # Below: teal with ivory arrows that point forward.
    under = np.where(tx.any("wing", "stab"), n[:, 1] < -0.02, n[:, 1] < -0.55)
    arrow = (z + 0.95 * ax - jet.tail) % 3.4
    low = bands(arrow, [0.55, 0.85, 1.0], [IVORY, TEAL, ORANGE, TEAL], w)
    col = np.where(under[:, None], low, col)
    # Fins: slanted from teal through ivory to orange.
    h = y + 0.45 * (z - jet.fin_z)
    m = (jet.fin_y + jet.fin_top) / 2 - 0.45 * 2.2
    fin = bands(h, [m - 0.55, m - 0.30, m - 0.18], [TEAL, IVORY, TEAL, ORANGE], w)
    return np.where(tx.any("fin")[:, None], fin, col)


def leader(jet, tx, grey, z):
    y, w = tx.p[:, 1], tx.edge
    main, trim = {
        "f16c": ((116, 26, 30), (206, 164, 62)),
        "f15c": ((24, 74, 58), (206, 164, 62)),
        "fa18c": ((26, 48, 98), (212, 214, 208)),
        "f22a": ((32, 54, 92), (214, 172, 68)),
        "f35a": ((132, 34, 34), (208, 212, 214)),
        "tejas": ((24, 46, 92), (214, 112, 48)),
    }[jet.name]
    # Coloured above a slanted line, with a double band along it.
    slant = y - jet.fin_y - 0.20 - 0.10 * (z - jet.fin_z)
    top = jet.fin_top - 0.34 - y
    fin = bands(slant, [0.10, 0.16, 0.22, 0.26], [main, trim, main, trim, main], w)
    fin = mix(fin, lin(trim), step(w, -w, top))
    fin = mix(grey, fin, step(-w, w, slant))
    col = np.where(tx.any("fin")[:, None], fin, grey)
    # A narrow collar behind the radome.
    ring = tx.any("body") & (z < jet.radome - 0.12)
    col = mix(col, lin(main), ring * step(w, -w, np.abs(z - jet.radome + 0.27) - 0.10))
    return mix(col, lin(trim), ring * step(w, -w, np.abs(z - jet.radome + 0.42) - 0.02))


def black(jet, tx, grey, z):
    x, y, _ = tx.p.T
    ax = np.abs(x)
    a, _ = soft(jet, tx, 0.40, 71)
    col = mix(np.tile(lin((33, 35, 39)), (len(x), 1)), lin((43, 46, 52)), step(0.52, 0.70, a))
    violet, steel = (92, 64, 142), (96, 104, 114)
    # A thin violet line inside the wing's tip and on the fins.
    tip = ax + 0.30 * (z - jet.star_wing[1]) - 0.91 * jet.half
    line = lambda v, half: step(tx.edge, -tx.edge, np.abs(v) - half)  # noqa: E731
    flat = tx.any("wing", "stab")
    col = mix(col, lin(violet), flat * line(tip, 0.045))
    col = mix(col, lin(steel), flat * line(tip - 0.11, 0.018))
    fin_drop = 0.82 if jet.name == "f35a" else 1.18
    slant = y + 0.30 * (z - jet.fin_z) - (jet.fin_top - fin_drop)
    fin = tx.any("fin")
    col = mix(col, lin(violet), fin * step(0.0, 0.5, slant) * 0.85)
    return mix(col, lin(steel), fin * line(slant, 0.022))


LOOKS = {
    "aggressor": Look(aggressor, 1.0, 0.36, (44, 50, 56), (40, 46, 52), (36, 42, 48), ("QX", (30, 34, 38)), "61", ("peaks", (150, 40, 34), (222, 214, 190)), None),
    "display": Look(display, 0.55, 0.50, (22, 40, 48), (22, 40, 48), (60, 66, 70), None, None, None, ("SORTIE", TEAL)),
    "leader": Look(leader, 0.9, 0.36, None, (48, 52, 55), None, ("ZL", None), "001", ("comet", (28, 32, 40), (212, 176, 80)), None),
    "black": Look(black, 0.9, 1.75, (104, 112, 122), (104, 112, 122), (92, 99, 108), ("NX", (132, 140, 150)), "13", ("owl", (30, 28, 44), (150, 140, 190)), None),
}


def with_place(emblem, place):
    picture, density = emblem
    return picture, place, density


def marks(jet, name, look, tpm):
    """Lettering, badges and national markings, as `fp.Decal`s."""
    t = fp.Lettering(FONT, tpm)
    star = look.star or ((66, 72, 77) if jet.name != "f16c" else (196, 200, 202))
    under = {"display": IVORY, "leader": (66, 72, 77)}.get(name, star)
    pale = look.pale or ((140, 146, 150) if jet.name == "f16c" else (92, 99, 104))
    place, size, service = jet.stencils(t, look.ink, pale)
    title, colour = look.title or (service, look.ink)
    side_star = (66, 72, 77) if name == "leader" else star
    for f in (L, R):
        z, y, h = jet.star_side
        t.image(*with_place(jet.emblem(h, side_star), (0, y, z)), f, ("body",))
        t.text(title, place, size, f, ("body",), colour)
        if jet.code is None:
            # India paints a serial and a flash where others have a code.
            g = jet.at
            t.text(jet.serials[name], g((0, 3.36, -5.02)), 0.13, f, ("fin",), look.ink if name != "leader" else (212, 206, 186))
            t.image(ep.flash(0.40, 0.27, f == L), g((0, 2.98, -5.02)), 900, f, ("fin",))
        elif look.code:
            text, c = look.code
            if name == "aggressor" and jet.name == "f22a":
                c = (218, 222, 224)
            elif name == "aggressor" and jet.name == "f35a":
                c = (226, 220, 198)
            c = c or (212, 206, 186)
            t.text(text, (0, jet.code[1], jet.code[0]), jet.code_h, f, ("fin",), c)
            t.text(look.number, (0, jet.number[1], jet.number[0]), 0.20, f, ("fin",), c)
        if look.badge:
            t.image(badge(*look.badge), (0, jet.badge[1], jet.badge[0]), 1000, f, ("body",))
    x, z, h = jet.star_wing
    t.image(*with_place(jet.emblem(h, star), (x, 0, z)), UP, ("wing",))
    t.image(*with_place(jet.emblem(h, under), (-x, 0, z)), DN, ("wing",))
    if jet.code is None:  # India marks both wings, above and below
        t.image(*with_place(jet.emblem(h, star), (-x, 0, z)), UP, ("wing",))
        t.image(*with_place(jet.emblem(h, under), (x, 0, z)), DN, ("wing",))
    return t.out


# --------------------------------------------------------------------------
# Reading the shipped model
# --------------------------------------------------------------------------
def local(nd):
    x, y, z, w = np.array(nd.get("rotation", [0, 0, 0, 1]), float) / np.linalg.norm(nd.get("rotation", [0, 0, 0, 1]))
    m = np.eye(4)
    m[:3, :3] = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)], [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                          [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]]) * np.array(nd.get("scale", [1, 1, 1]))
    m[:3, 3] = nd.get("translation", [0, 0, 0])
    return m


def read_mesh(glb):
    """Corners, normals, texture coordinates and node name of every painted
    triangle, in the pose in which the paint was made: gear doors shut."""
    nodes = glb.json["nodes"]
    parent = {c: i for i, nd in enumerate(nodes) for c in nd.get("children", [])}
    index = {nd["name"]: i for i, nd in enumerate(nodes)}
    out = [], [], [], []
    for i, nd in enumerate(nodes):
        if "mesh" not in nd:
            continue
        k = index[nd["name"] + "_alt"] if nd["name"].startswith("gear_door") else i
        m = local(nodes[k])
        while k in parent:
            k = parent[k]
            m = local(nodes[k]) @ m
        for pr in glb.json["meshes"][nd["mesh"]]["primitives"]:
            if "baseColorTexture" not in glb.json["materials"][pr["material"]]["pbrMetallicRoughness"]:
                continue
            f = glb.accessor(pr["indices"]).astype(int).reshape(-1, 3)
            a = pr["attributes"]
            out[0].append((glb.accessor(a["POSITION"]) @ m[:3, :3].T + m[:3, 3])[f])
            out[1].append((glb.accessor(a["NORMAL"]) @ m[:3, :3].T)[f])
            out[2].append(glb.accessor(a["TEXCOORD_0"])[f])
            out[3].extend([nd["name"]] * len(f))
    return np.concatenate(out[0]), np.concatenate(out[1]), np.concatenate(out[2]).astype(float), np.array(out[3])


def picture(glb, name):
    i = next(i for i, im in enumerate(glb.json["images"]) if im["name"] == name)
    return lin(np.asarray(Image.open(io.BytesIO(glb.image_bytes(i))).convert("RGB")))


class Canvas:
    """The texels of one jet: where they are, what they are and their wear."""

    def __init__(self, jet, log):
        self.jet = jet
        path = os.path.join(ROOT, "data", "aircraft", jet.name, jet.name + "_{}_lod0.glb")
        glb = ak.Glb(path.format("high"))
        self.today, self.potato = picture(glb, "albedo"), picture(ak.Glb(path.format("potato")), "albedo")
        self.size = size = len(self.today)
        p, n, uv, node = read_mesh(glb)
        # Mirrored parts share texels. Paint them as the first one, to port.
        corner = np.round(np.sort(uv[..., 0] * 4096 + uv[..., 1] * 7, axis=1), 2)
        _, first, group, count = np.unique(corner, axis=0, return_index=True, return_inverse=True, return_counts=True)
        shared = count[group.ravel()] > 1
        keep = np.sort(first)
        p, n, uv, node, shared = p[keep], n[keep], uv[keep], node[keep], shared[keep]
        owner, bary = ak.rasterize(uv, size)
        self.mask = mask = owner >= 0
        own, w = owner[mask], bary[mask].astype(np.float64)
        tx = self.tx = fp.Texels()
        tx.p = np.einsum("ij,ijk->ik", w, p[own])
        tx.n = np.einsum("ij,ijk->ik", np.clip(w, 0, 1), n[own])
        tx.n /= np.maximum(np.linalg.norm(tx.n, axis=1, keepdims=True), 1e-9)
        a, b = uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]
        flat = np.abs(a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0])
        real = np.linalg.norm(np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0]), axis=1)
        self.px = (np.sqrt(real / np.maximum(flat, 1e-14)) / size)[own].clip(1e-4, 0.1)
        self.tpm = 1 / np.median(self.px)
        self.shared, node = shared[own], node[own]
        log(f"{len(own)} texels, {self.tpm:.0f} per metre")

        v, f = ak.weld(np.concatenate([uv, np.zeros((*uv.shape[:2], 1))], 2), 6)
        self.n4 = ak.value_noise(tx.p * 5.0, 2).astype(np.float32)
        grey = self.sort_surfaces(ak.components(f, len(v))[own], node, log)
        self.grey = grey
        self.measure_wear(grey, log)

    def as_surface(self, name):
        return texels([name], np.zeros(len(self.tx.p), int), self.tx.p, self.tx.n)

    def sort_surfaces(self, chart, node, log):
        """Finds what each chart of the atlas is: the surface whose colour in
        the paint scripts is nearest to today's. Gives today's clean greys."""
        jet, tx, today = self.jet, self.tx, self.today[self.mask]
        names = list(jet.skins) + [n for n in fp.SURF if n not in jet.skins and n not in jet.small]
        near, plain = [], []
        for name in names:
            t = self.as_surface(name)
            col, rough, *_ = fp.base_colours(t, t.names)
            if name in jet.skins:
                jet.old_grey(t, col, rough, self.n4)
                plain.append(col)
            near.append(np.abs(np.log((today + 0.004) / (col + 0.004))).mean(1).astype(np.float32))
        near = np.stack(near, 1)
        moving = lambda *k: np.any([np.char.startswith(node, a) for a in k], 0)  # noqa: E731
        x, y, _ = tx.p.T
        z = tx.p[:, 2]
        fin = moving("rudder") | ((y > jet.fin_y) & (z < jet.fin_z) & (np.abs(np.abs(x) - jet.fin_x) < jet.fin_w))
        stab = moving("stabilator")
        wing = moving("flaperon", "lef_", "flap_") | ((np.abs(x) > jet.wing_x) & ~stab & ~fin & (z > jet.tail + 1.5))
        zone = np.select([fin, stab, wing], [1, 2, 3], 0)
        _, chart = np.unique(chart, return_inverse=True)
        order = np.argsort(chart, kind="stable")
        ends = np.searchsorted(chart[order], np.arange(chart.max() + 2))
        skins, what = len(jet.skins), np.zeros(chart.max() + 1, int)
        stain = self.stain() if jet.stained else None
        for i in range(chart.max() + 1):
            e = np.median(near[order[ends[i] : ends[i + 1]]], 0)
            what[i] = e[:skins].argmin()
            # Greys of the skin and of some hardware are close. Skin wins ties.
            if e[:skins].min() > 0.16 or e.min() < e[:skins].min() - 0.09:
                what[i] = e.argmin()
            # A stripe or badge must not pass for hardware.
            own = order[ends[i] : ends[i + 1]]
            if len(own) > 1000 and fin[own].mean() > 0.5 and tx.p[own, 1].mean() > jet.fin_y + 0.06:
                what[i] = names.index("fin")
            elif names[what[i]] in jet.plates and np.median(z[own]) < -4.5:
                what[i] = names.index("aft")
            elif getattr(jet, "is_aft_belly", lambda *_: False)(names[what[i]], tx.p[own].mean(0), len(own)):
                what[i] = names.index("fus")
            elif what[i] < skins and jet.is_nozzle(tx.p[own].mean(0)):
                what[i] = skins + e[skins:].argmin()
            if what[i] >= skins and stain is not None and is_shaded(stain[own]):
                what[i] = names.index("fus")
        kind = what[chart]
        hardware = moving("missile", "nozzle_petal", "nozzle_flap", "tailhook", "gear_nose", "gear_main")
        self.skin = (kind < skins) & ~hardware
        if jet.swatch_z is not None:
            self.skin &= ~((np.abs(y) < 0.001) & (np.abs(z - jet.swatch_z) < 0.07))
        # `zones` is for new paint, `kind` for taking the old one off.
        self.zones = texels(["body", "fin", "stab", "wing"], zone, tx.p, tx.n)
        self.kinds = texels(names, kind, tx.p, tx.n)
        # Half the width over which a painted edge blends: about a texel.
        self.zones.edge = np.maximum(0.7 * self.px, 0.004)
        log(f"{self.skin.mean():.0%} of the texels are painted skin")
        return np.stack(plain)[np.minimum(kind, skins - 1), np.arange(len(kind))]

    def stain(self):
        """Today's picture over body paint with the heat stain on it, as logarithms."""
        t = self.as_surface("fus")
        col, rough, *_ = fp.base_colours(t, t.names)
        self.jet.old_grey(t, col, rough, self.n4)
        hot, metal = self.jet.hot(t, self.n4)
        col = mix(col, lin(metal), np.asarray(hot, np.float32))
        return np.log((self.today[self.mask] + 0.004) / (col + 0.004))

    def spread(self, value, hole):
        """Fills the texels in `hole` from around them, on the atlas."""
        size = self.size
        img, ok = np.zeros((size, size, value.shape[1]), np.float32), np.zeros((size, size), bool)
        img[self.mask], ok[self.mask] = value, self.skin & ~hole
        img[~ok] = 0
        # Averages over ever larger squares; the smallest that has enough wins.
        out, need = value.copy(), hole.copy()
        for r in (3, 6, 12, 24, 48, 96):
            weight = box(ok.astype(np.float32)[..., None], r)[self.mask][:, 0]
            mean = box(img, r)[self.mask] / np.maximum(weight, 1e-6)[:, None]
            take = need & (weight > 0.22)
            out[take] = mean[take]
            need &= ~take
        out[need] = 1
        return out

    def measure_wear(self, grey, log):
        jet, k = self.jet, self.kinds
        self.line, rivet = fp.panel_lines(as_classes(self), jet.panels(), self.px)
        hot, self.metal = jet.hot(k, self.n4)
        self.hot = np.asarray(hot, np.float32) * self.skin
        lead = self.zones.any("wing", "stab", "fin") & (k.n[:, 2] > 0.55)
        self.chip = (lead * step(0.70, 0.80, ak.value_noise(k.p * 70.0, 31).astype(np.float32)) * 0.6).astype(np.float32)
        model = self.finish(grey)
        self.rivet = rivet
        ink = (1 - 0.64 * self.line) * (1 - 0.23 * rivet)
        self.wear = self.today[self.mask] / np.maximum(model, 1e-3) / ink[:, None]
        hole = self.old_marks()
        log(f"{hole.sum()} texels of old markings taken off")
        fill = self.spread(self.wear, hole)
        grain = 1 + (ak.value_noise(k.p * 38.0, 3).astype(np.float32) - 0.5) * 0.06
        self.wear[hole] = (fill * grain[:, None])[hole]
        self.keep = ~self.skin | jet.lamps(k)

    def old_marks(self):
        """Texels in or next to a marking of today: far too dark, too light or
        coloured for wear, inside the places where the scripts put markings."""
        k, w = self.kinds, self.wear
        inside = np.zeros(len(w), bool)
        for (a, b), lo, hi, (ax, sg) in self.jet.old_marks(FONT, self.tpm):
            u, v = k.p[:, a], k.p[:, b]
            inside |= (u > lo[0] - 0.05) & (u < hi[0] + 0.05) & (v > lo[1] - 0.05) & (v < hi[1] + 0.05) & (k.n[:, ax] * sg > 0.25)
        mean = w.mean(1)
        # Compared with the neighbourhood, so that soot is not taken for ink.
        img = np.ones((self.size, self.size, 1), np.float32)
        img[self.mask] = np.where(self.skin, mean.clip(0.4, 1.4), 1)[:, None]
        around = box(img, 40)[self.mask][:, 0].clip(0.6, 1.1)
        odd = (mean < 0.80 * around) | (mean > 1.22 * around) | (w.max(1) > 1.12 * w.min(1) + 0.02)
        odd &= inside & self.skin & (self.line < 0.25) & (self.hot < 0.02)
        img = np.zeros((self.size, self.size), bool)
        img[self.mask] = odd
        near = box(img.astype(np.float32)[..., None], 3)[..., 0] > 0.03
        return near[self.mask] & inside & self.skin

    def finish(self, col):
        """Bare hot metal and chipped edges over a clean coat."""
        return mix(mix(col, lin(self.metal), self.hot), lin(CHIP), self.chip)

    def paint(self, name):
        jet, look = self.jet, LOOKS[name]
        z = self.zones.p[:, 2]
        col = np.array(look.paint(jet, self.zones, self.grey, z), np.float32)
        rough = np.zeros(len(col), np.float32)
        # Lettering stays off the shared parts, where one side would mirror it.
        zone = np.where(self.shared, len(self.zones.names), self.zones.mat)
        own = texels(self.zones.names, zone, self.zones.p, self.zones.n)
        for d in marks(jet, name, look, self.tpm):
            d.apply(own, col, rough)
        col = self.finish(col)
        ink = 1 + (look.seam - 1) * self.line
        ink = ink * (1 + (0.35 if look.seam > 1 else -0.23) * self.rivet)
        col = col * np.maximum(self.wear, 0.02) ** look.wear * ink[:, None]
        today = self.today[self.mask]
        col = np.where(self.keep[:, None], today, col).clip(0, 1).astype(np.float32)
        full = np.zeros((self.size, self.size, 3), np.float32)
        full[self.mask] = col
        full = ak.bleed(full, self.mask, 12)
        # Potato's picture holds occlusion as well. It is today's small
        # picture over today's large one, so both tiers show the same paint.
        old, new = halve(self.today), halve(full)
        shade = ((self.potato + 0.002) / (old + 0.002)).mean(2, keepdims=True).clip(0.1, 1.15)
        small = (new * shade).clip(0, 1)
        painted = np.zeros((self.size, self.size, 1), np.float32)
        painted[self.mask] = ~self.keep[:, None]
        small = np.where(halve(painted) > 0, small, self.potato)
        return {"high": byte(full), "potato": byte(small)}


def texels(names, mat, p, n):
    """Texels whose surface is `names[mat]`, as the paint scripts want them."""
    t = fp.Texels()
    t._cache, t.names, t.mat, t.p, t.n = {}, names, mat, p, n
    return t


def is_shaded(stain):
    """Whether a chart is body paint that only lies in shade. Shade darkens
    red, green and blue alike. Hardware has a hue of its own, or is darker."""
    hue = np.median(stain - stain.mean(1, keepdims=True), 0)
    return np.abs(hue).max() < 0.01 and np.exp(np.median(stain)) > 0.57


def as_classes(canvas):
    """`panel_lines` asks for surfaces by the paint scripts' names."""
    z, k = canvas.zones, canvas.kinds
    mat, names = k.mat.copy(), list(dict.fromkeys([*k.names, "fin", "stab", "wing"]))
    for zone in ("fin", "stab", "wing"):
        mat[z.any(zone) & canvas.skin] = names.index(zone)
    return texels(names, mat, k.p, k.n)


def box(img, r):
    """Mean over a square of side 2r + 1."""
    for axis in (0, 1):
        pad = [(0, 0)] * img.ndim
        pad[axis] = (r + 1, r)
        c = np.cumsum(np.pad(img, pad, mode="edge"), axis, dtype=np.float64)
        n = c.shape[axis]
        img = ((np.take(c, range(2 * r + 1, n), axis) - np.take(c, range(0, n - 2 * r - 1), axis)) / (2 * r + 1)).astype(np.float32)
    return img


def halve(a):
    h = len(a) // 2
    return a.reshape(h, 2, h, 2, -1).mean((1, 3))


def byte(a):
    return np.round(linear_to_srgb(a) * 255).astype(np.uint8)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--jet", required=True, choices=sorted(JETS))
    ap.add_argument("--only", nargs="*", default=list(LOOKS), choices=list(LOOKS))
    ap.add_argument("--out", help="default: data/aircraft/<jet>/liveries")
    a = ap.parse_args()
    out = a.out or os.path.join(ROOT, "data", "aircraft", a.jet, "liveries")
    os.makedirs(out, exist_ok=True)
    log = lambda s: print(f"{a.jet}: {s}", flush=True)  # noqa: E731
    canvas = Canvas(JETS[a.jet], log)
    for name in a.only:
        for tier, img in canvas.paint(name).items():
            path = os.path.join(out, f"{name}_{tier}.png")
            Image.fromarray(img).save(path, optimize=True)
            log(f"{name} {tier}: {os.path.getsize(path) / 1e6:.2f} MB")


if __name__ == "__main__":
    main()
