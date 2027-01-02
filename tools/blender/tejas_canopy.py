"""The sill, arches and glass of the Tejas Mk 1, seen from its seat.

`GLASS` was measured on the source model of `tejas_external.py`, so the cockpit
and the outside of the jet have the same shape. Lengths are metres from the
pilot's eye: `f` ahead, `r` to the right, `u` up.
ESTIMATED: the sections of the frames, the latches and the rear bulkhead.
"""

from __future__ import annotations

import math

import numpy as np

import cockpit_f16c as f16
from cockpit_f16c import TO_BLENDER, Cockpit, node_frame
from cockpit_kit import box, frame, grid, lathe, rotate, translate, tube

# f, half width, lower edge, top.
GLASS = np.array([
    (-0.87, 0.346, -0.196, 0.218), (-0.60, 0.372, -0.238, 0.241), (-0.30, 0.389, -0.288, 0.266), (0.00, 0.389, -0.341, 0.273),
    (0.30, 0.383, -0.365, 0.226), (0.50, 0.373, -0.370, 0.170), (0.70, 0.356, -0.373, 0.093), (0.90, 0.334, -0.376, 0.010),
    (1.10, 0.297, -0.380, -0.082), (1.30, 0.244, -0.385, -0.176), (1.45, 0.177, -0.388, -0.250), (1.55, 0.111, -0.390, -0.311),
    (1.64, 0.015, -0.391, -0.380),
])
REAR, TIP = GLASS[0, 0], GLASS[-1, 0]
# The arch between windscreen and hood leans forward: f at the height of the eye, and f for each metre up.
BOW_F, BOW_LEAN = 0.416, 0.653
# The renderer draws the seal and the wear of a pane from its node's origin: on the
# sill, in the middle, with the axes along it. The hood's sill rises to the rear.
# Where the hood turns is `HINGE_ASIDE_M` in `crates/sortie-render/src/cockpit.rs`.
PANE = (0.0, -0.60, -0.368)
HOOD, HOOD_SLOPE_DEG = (0.0, -0.87, -0.210), -8.6


def shape(f, column):
    """Smooth curve through a column of `GLASS`."""
    xs, ys = GLASS[:, 0], GLASS[:, column]
    f = min(max(f, xs[0]), xs[-1])
    i = min(int(np.searchsorted(xs, f, side="right")) - 1, len(xs) - 2)
    slopes = np.gradient(ys, xs)
    h = xs[i + 1] - xs[i]
    t = (f - xs[i]) / h
    return float((1 + 2 * t) * (1 - t) ** 2 * ys[i] + t * (1 - t) ** 2 * h * slopes[i]
                 + t * t * (3 - 2 * t) * ys[i + 1] + t * t * (t - 1) * h * slopes[i + 1])


def rail_r(f):
    return max(shape(f, 1), 0.0) + 0.002


def rail_u(f):
    return shape(f, 2)


def deck_u(r, f):
    """Top of the glare shield, always a hand's breadth under the glass."""
    centre = min(-0.155 - 0.095 * max(0.0, (f - 0.5) / 0.8) ** 1.3, shape(f, 3) - 0.045)
    edge = min(centre, rail_u(f) + 0.006)
    s = min(1.0, abs(r) / max(rail_r(f) - 0.018, 1e-3))
    # Square shoulders: the panel under it is as wide as the sill.
    return centre + (edge - centre) * s**8


def sill_shift(f):
    return rail_r(f) - 0.418, rail_u(f) + 0.262


def wall_profile(f):
    """The wall leans in under the sill, which is narrower and lower here."""
    r, u = rail_r(f) - 0.012, rail_u(f) - 0.016
    return [(0.425, -0.560), (0.446, -0.490), (0.446, min(-0.370, u - 0.062)), (0.45 * r + 0.55 * 0.446, u - 0.020), (r + 0.25 * max(f - 0.4, 0.0) ** 2, u)]


def fit() -> None:
    """Puts these shapes in the place of the F-16C's."""
    f16.rail_r, f16.rail_u, f16.deck_u = rail_r, rail_u, deck_u
    f16.canopy_top = lambda f: shape(f, 3)
    f16.sill_shift, f16.wall_profile, f16.DECK_END = sill_shift, wall_profile, 1.60
    f16.UNDER_INSET = 0.075
    # Above the sill, which is narrower here, the plate is no wider than the panel.
    f16.BACKING = [(440, -350), (440, -250), (352, -205), (352, -84), (300, -30), (120, 4)]


def around(f, turn, inset=0.0, lift=0.024):
    """Point of the glass at `f`, `turn` radians round from the right sill."""
    u0 = rail_u(f) + lift
    k = max(math.sin(turn), 0.0) ** (1 / 1.3)
    return np.array([(shape(f, 1) - inset) * math.cos(turn), f, u0 + (shape(f, 3) - u0 - inset) * k])


def at_bow(turn, ahead=0.0, inset=0.0):
    """The same, in the leaning plane `ahead` of the middle of the arch."""
    f = BOW_F + ahead
    for _ in range(30):
        q = around(f, turn, inset)
        f += 0.6 * (BOW_F + ahead + BOW_LEAN * q[2] - f)
    return around(f, turn, inset)


def arch(c, add, at, half, deep, mat="black"):
    """Frame along an arch: flat against the glass, rounded towards the pilot."""
    ts = np.linspace(0, math.pi, c.seg(40, 18) + 1)
    section = [(half, 0.002), (half * 0.9, deep * 0.75), (half * 0.45, deep), (-half * 0.45, deep), (-half * 0.9, deep * 0.75), (-half, 0.002), (half, 0.002)]
    rows = [[at(t, a, d) * 1e3 for t in ts] for a, d in section]
    add(grid(rows, mat, smooth_deg=50).outward(), 0.7)


def rail_along(c, add, fs):
    for side in (-1, 1):
        f16.rail(c, add, fs, side)


def glass(c, fs_of):
    """Clear pane as rows from `fs_of(turn)`, one row for each step along it."""
    turns = np.linspace(0, math.pi, c.seg(28, 12) + 1)
    rows = [[around(f, t) * 1e3 for t, f in zip(turns, line)] for line in np.array([fs_of(t) for t in turns]).T]
    return grid(rows, "glass", smooth_deg=80).facing((0, 0, 0))


def windscreen(c: Cockpit) -> None:
    """What stays when the hood opens: sill, arch and pane."""
    add = lambda part, density=0.7: c.s(part, density=density)  # noqa: E731
    sill = BOW_F + BOW_LEAN * (rail_u(0.2) + 0.02)
    rail_along(c, add, TIP - (TIP - sill) * np.linspace(0, 1, c.seg(26, 12) + 1) ** 1.3)
    arch(c, add, lambda t, a, d: at_bow(t, 0.034 + a, d), 0.015, 0.018)
    n = c.seg(20, 10)
    c.plain["windscreen_glass"] = (glass(c, lambda t: TIP - (TIP - at_bow(t, 0.034)[1]) * np.linspace(0, 1, n + 1) ** 1.2), TO_BLENDER @ translate(*PANE))


def hood(c: Cockpit) -> None:
    """Sill, arches and pane that swing to the right about the starboard sill."""
    m = node_frame(c, "canopy", HOOD) @ rotate("X", HOOD_SLOPE_DEG)
    c.b.pivots["canopy"] = m

    def add(part, density=0.7, mm=None):
        c.b.add(part, TO_BLENDER if mm is None else TO_BLENDER @ mm, "canopy", "tub", None, density)

    sill = BOW_F + BOW_LEAN * (rail_u(0.2) + 0.02) - 0.02
    rail_along(c, add, np.linspace(sill, REAR, c.seg(30, 14) + 1))
    arch(c, add, lambda t, a, d: at_bow(t, -0.008 + a, d), 0.022, 0.026)
    arch(c, add, lambda t, a, d: around(REAR + 0.03 + a, t, d), 0.028, 0.026)
    for side in (-1, 1):
        for f in np.linspace(sill - 0.06, -0.60, c.seg(9, 0)):
            add(lathe([(4, 0), (3.6, 1.6), (0, 2)], 8, "steel"), 0.6, frame((side * (rail_r(f) - 0.0145), f, rail_u(f) + 0.002), (0, side, 0), (0, 0, 1)))
        # Grab handle on the sill and hooks that lock the hood.
        r, u = 1e3 * rail_r(0.06), 1e3 * rail_u(0.06)
        add(tube([(side * (r - 12), 110, u), (side * (r - 32), 102, u + 4), (side * (r - 32), 12, u + 4), (side * (r - 12), 4, u)], 5, c.seg(8, 5), "steel"))
        for f in (-0.12, -0.45):
            add(box(12, 46, 16, "steel", 2), 0.6, translate(side * (rail_r(f) - 0.018), f, rail_u(f) + 0.006))
    # Two lugs on the front arch.
    for deg in (62, 118) if c.high else ():
        q = at_bow(math.radians(deg), -0.008, 0.030)
        add(box(26, 14, 14, "steel", 2), 0.6, translate(*q))
    n = c.seg(18, 9)
    c.plain["canopy_glass"] = (glass(c, lambda t: np.linspace(at_bow(t, -0.008)[1], REAR, n + 1)), m)


def bulkhead(c: Cockpit) -> None:
    """Shelf behind the seat and the wall that closes the spine, which stay."""
    f = REAR - 0.012
    ts = np.linspace(0, math.pi, c.seg(24, 12) + 1)
    edge = [around(f, t, 0.004) * 1e3 for t in ts]
    low = [np.array([p[0], p[1], 1e3 * rail_u(f) - 60]) for p in edge]
    c.s(grid([low, edge], "wall").facing((0, 0, 0)), density=0.35)
    shelf = [[(s * 1e3 * (rail_r(g) - 0.010), 1e3 * g, 1e3 * (rail_u(g) - 0.020)) for s in np.linspace(-1, 1, 5)] for g in np.linspace(-0.62, f, 5)]
    c.s(grid(shelf, "tub").facing((0, -700, 900)), density=0.35)
    # Round cover with its bolts, and two pipes up the wall.
    c.s(lathe([(78, 0), (78, 8), (66, 11), (60, 5), (0, 5)], c.seg(28, 12), "steel"), frame((0.0, f + 0.004, 0.040), (-1, 0, 0), (0, 0, 1)), density=0.5)
    for k in range(c.seg(12, 0)):
        a = math.tau * k / 12
        c.s(lathe([(4, 0), (3.6, 2), (0, 2.4)], 6, "steel"), frame((0.072 * math.cos(a), f + 0.0145, 0.040 + 0.072 * math.sin(a)), (-1, 0, 0), (0, 0, 1)), key="lidbolt", density=0.5)
    for r in (-0.205, 0.190, 0.215):
        c.s(tube([(1e3 * r, 1e3 * f + 14, -215), (1e3 * r, 1e3 * f + 14, 60), (0.8e3 * r, 1e3 * f + 12, 130)], 8, c.seg(8, 5), "rubber" if r < 0 else "steel"), density=0.4)
