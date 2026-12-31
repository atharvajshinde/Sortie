"""Paints the four liveries of the fictional XF-15 Altair (`altair_external.py`).

`first magnitude` goes into the model; the pictures of the others are written
beside it. All four are painted from the same texels, so panel lines, wear and
occlusion agree. `twin_jets_paint.py` does everything that is not listed here.
There are no marks of a real unit, service or company.

The constellation Aquila lies across the back and wings. Its stars have their
real places relative to each other, read from data/sky/stars.csv (Wikidata,
CC0; see assets/CREDITS.md).
"""

from __future__ import annotations

import math
import os
import types

import numpy as np
from PIL import Image

import airframe_kit as ak
import f16c_paint as fp
import stealth_jets_detail as dt
import stealth_jets_paint as sp
import twin_jets_paint as tp
from cockpit_kit import linear_to_srgb
from f16c_paint import SKIN, Lettering, lin, mix, step

SCRIPT = "altair_external.py"
HERE = os.path.dirname(os.path.abspath(__file__))
STARS = os.path.join(HERE, "..", "..", "data", "sky", "stars.csv")
LIVERIES_TO = None  # set by `altair_external.py`
RADOME = 7.72

MIDNIGHT, SILVER, GOLD, WHITE = (16, 28, 62), (178, 185, 194), (234, 186, 68), (238, 241, 245)
RADOME_COL = (24, 30, 46)
NAVY = (16, 24, 50)
fp.SURF["name"] = (GOLD, 0.16, 0.90, 0.0)
# Sides of the nozzle's petals: scorched gunmetal titanium on every livery.
fp.SURF["petal_side"] = ((46, 44, 43), 0.32, 0.84, 0.0)

# --------------------------------------------------------------------------
# Aquila
# --------------------------------------------------------------------------
# Right ascension and declination of 2000 in degrees, to find each star in the
# table; the place used is the table's.
AQUILA = {
    "altair": (297.70, 8.87), "tarazed": (296.56, 10.61), "alshain": (298.83, 6.41), "delta": (291.37, 3.11), "zeta": (286.35, 13.86),
    "epsilon": (284.91, 15.07), "theta": (302.83, -0.82), "eta": (298.12, 1.01), "lambda": (286.56, -4.88),
}
LINES = [("tarazed", "altair"), ("altair", "alshain"), ("altair", "delta"), ("delta", "zeta"), ("zeta", "epsilon"), ("delta", "eta"), ("eta", "theta"), ("delta", "lambda")]
# Altair's place on the spine (CG frame) and metres for one degree of sky. The
# figure is turned so that the eagle's wings lie along the jet's.
ALTAIR_Z = -0.15
M_PER_DEG = 0.325


def aquila():
    """Name to (x, z, magnitude) on the back of the jet, seen from above as
    the constellation is seen in the sky."""
    rows = [tuple(map(float, r.split(","))) for r in open(STARS) if r[:1].isdigit()]
    found = {}
    for name, (ra, dec) in AQUILA.items():
        best = min(rows, key=lambda r: math.hypot((r[0] - ra) * math.cos(math.radians(dec)), r[1] - dec))
        assert math.hypot(best[0] - ra, best[1] - dec) < 0.05, name
        found[name] = best
    ra0, dec0 = (math.radians(v) for v in found["altair"][:2])
    flat = {}
    for name, (ra, dec, mag, _) in found.items():
        # Gnomonic projection about Altair, in degrees. East is to the left
        # with north up, and port is on the left with the nose up.
        a, d = math.radians(ra), math.radians(dec)
        k = math.sin(dec0) * math.sin(d) + math.cos(dec0) * math.cos(d) * math.cos(a - ra0)
        e = math.degrees(math.cos(d) * math.sin(a - ra0) / k)
        n = math.degrees((math.cos(dec0) * math.sin(d) - math.sin(dec0) * math.cos(d) * math.cos(a - ra0)) / k)
        flat[name] = (e, n, mag)
    dx, dz = (flat["theta"][i] - flat["zeta"][i] for i in (0, 1))
    turn = -math.atan2(dz, dx)
    c, s = math.cos(turn), math.sin(turn)
    return {k: (M_PER_DEG * (e * c - n * s), ALTAIR_Z + M_PER_DEG * (e * s + n * c), mag) for k, (e, n, mag) in flat.items()}


def soft(d, px):
    """1 inside a shape and 0 outside, from the signed distance to its edge."""
    return np.clip(0.5 - d / np.maximum(px, 0.004), 0, 1).astype(np.float32)


def star_shape(x, z, r, points, inner):
    """Rough signed distance to a star of `points` tips, one of them forward."""
    a = np.arctan2(x, z)
    w = np.abs((a / (2 * math.pi) * points + 0.5) % 1 - 0.5) * 2 * math.pi / points
    rr = np.hypot(x, z)
    p, q = rr * np.cos(w), rr * np.sin(w)
    h = math.pi / points
    ax, ay, bx, by = r, 0.0, r * inner * math.cos(h), r * inner * math.sin(h)
    nx, ny = by - ay, ax - bx
    n = math.hypot(nx, ny)
    return ((p - ax) * nx + (q - ay) * ny) / n


def constellation(tx, px, line, dots, gold, wide=0.036):
    """Colours and strengths of the figure: lines, stars and Altair."""
    x, _, z = tx.p.T
    up = tx.any("fus", "wing") & (tx.n[:, 1] > 0.30)
    places = aquila()
    ink = np.zeros(len(x), np.float32)
    for a, b in LINES:
        p, q = np.array(places[a][:2]), np.array(places[b][:2])
        d = q - p
        length = np.linalg.norm(d)
        d = d / length
        rx, rz = x - p[0], z - p[1]
        t = rx * d[0] + rz * d[1]
        # The lines stop short of the stars.
        gap = [0.40 if n == "altair" else 0.17 for n in (a, b)]
        off = np.abs(rx * d[1] - rz * d[0])
        ink = np.maximum(ink, soft(np.maximum(off - wide / 2, np.maximum(gap[0] - t, t - (length - gap[1]))), px))
    marks = np.zeros(len(x), np.float32)
    for name, (cx, cz, mag) in places.items():
        if name != "altair":
            r = 0.175 - 0.022 * (mag - 2.7)
            marks = np.maximum(marks, soft(star_shape(x - cx, z - cz, r, 4, 0.36), px))
    cx, cz, _ = places["altair"]
    big = soft(star_shape(x - cx, z - cz, 0.36, 8, 0.52), px)
    return [(ink * up, line), (marks * up, dots), (big * up, gold)]


# --------------------------------------------------------------------------
# Pieces that the liveries share
# --------------------------------------------------------------------------
def edges(j, tx, width):
    """Edges of the canards, all round, and the tips of the fins."""
    x, y, z = tx.p.T
    c = j.canard
    s = (tx.p - c["root"]) @ c["out"]
    back = c["root"][2] - z
    import altair_external as ax

    s0 = np.clip(s, 0, ax.CANARD_SPAN)
    front = back - s0 * math.tan(math.radians(ax.CANARD_SWEEP))
    chord = ax.CANARD_CHORDS[0] + (ax.CANARD_CHORDS[1] - ax.CANARD_CHORDS[0]) * s0 / ax.CANARD_SPAN
    on = tx.any("stab") & (z > j.at((0, 0, -0.6))[2])
    k = math.cos(math.radians(ax.CANARD_SWEEP))
    d = np.minimum(np.minimum(front * k, (chord - front) * 0.98), ax.CANARD_SPAN - s)
    canard = on * soft(d - width, tx.px)
    tip = tx.any("fin") * soft(j.at((0, 5.36, 0))[1] - y - 0.16 * (z - j.at((0, 0, -7.7))[2]), tx.px)
    return canard, tip


def is_canard(j, tx):
    return tx.any("stab") & (tx.p[:, 2] > j.at((0, 0, -0.6))[2])


def above(j, tx, y0, y1):
    """1 on upper sides, 0 on lower ones, fading cleanly along the fuselage flanks."""
    x, y, z = tx.p.T
    n = tx.n[:, 1]
    flank = step(y0, y1, y + 0.04 * (ak.value_noise(tx.p * 1.1, 5).astype(np.float32) - 0.5))
    body = np.clip(flank + step(0.55, 0.95, n) * 0.6, 0, 1) * step(-0.75, -0.25, n)
    # Keep the entire upper spine, canopy sill, and aft cockpit deck midnight blue
    # (prevents vertical bulkheads behind the seat from turning bright silver).
    deck = tx.any("fus") & (y > j.at((0, 2.35, 0))[1]) & (np.abs(x) < 0.85)
    body = np.where(deck, 1.0, body)
    return np.where(tx.any("wing", "stab"), step(-0.10, 0.02, n), body).astype(np.float32)


def painted(tx):
    return tx.any("fus", "nac", "wing", "fin", "stab", "antenna", "rail")


def plain_parts(tx, col, skin_dark):
    """Fittings that should match the paint round them."""
    col[tx.any("bolt", "seam")] = lin(skin_dark)


def engines_bare(j, tx, col, rough, metal, noise, amount=1.0):
    """Panel-locked brushed bare titanium round the engines with crisp heat temper bands."""
    x, y, z = tx.p.T
    n1, n4, n30 = noise
    c = j.at(j.d["nozzles"][0])
    near = step(1.22, 1.04, np.hypot(np.abs(x) - c[0], y - c[1]))
    body = tx.any("fus", "nac") * near
    # Sawtooth panel termination line along circumferential stations.
    ang = np.arctan2(y - c[1], np.abs(x) - c[0])
    front = c[2] + 3.05 + 0.08 * np.abs((ang / (2 * math.pi) * 14) % 1 - 0.5)
    bare = body * soft(z - front, tx.px) * amount
    # Individual titanium sheet panels (quantised along Z frames and radial sectors).
    ring_id = np.floor((front - z) / 0.56)
    sec_id = np.floor((ang + math.pi) / (math.pi / 6.0)) + 20.0 * (x > 0)
    panel_cell = np.stack([ring_id, sec_id, np.zeros_like(ring_id)], 1)
    p_var = ak.value_noise(panel_cell + 0.37, 91).astype(np.float32)
    # Fine axial brushed titanium grain along Z.
    brush = ak.value_noise(tx.p * (140.0, 140.0, 4.5), 92).astype(np.float32)
    # Metallurgical heat-temper gradient: raw titanium -> straw -> copper-bronze -> violet-cobalt near collar.
    t = np.clip((front - z) / 2.45, 0, 1)
    u = np.clip(t * 0.92 + 0.14 * (p_var - 0.5) + 0.09 * (n4 - 0.5) + 0.04 * (n1 - 0.5), 0, 1)
    shades = [
        (166, 165, 162),  # raw brushed titanium
        (180, 174, 152),  # light straw temper
        (186, 156, 102),  # warm golden-bronze
        (146, 112, 114),  # plum-bronze transition
        (92, 106, 150),   # cobalt-violet heat band
        (114, 134, 158),  # pale blue-steel
        (134, 132, 128),  # annealed titanium at lip
    ]
    at = np.array([0.0, 0.24, 0.44, 0.58, 0.72, 0.86, 1.0])
    stain = np.stack([np.interp(u, at, lin(np.array(shades))[:, k]) for k in range(3)], 1).astype(np.float32)
    # Crisp dark seam bands at panel frames + brushed metal sheen modulation.
    frame_d = np.abs(((front - z) / 0.56) % 1 - 0.5) * 0.56
    frame_line = step(0.016, 0.005, frame_d)
    sec_d = np.abs(((ang + math.pi) / (math.pi / 6.0)) % 1 - 0.5) * (math.pi / 6.0)
    sec_line = step(0.025, 0.008, sec_d)
    sheet_seam = np.maximum(frame_line, sec_line)
    stain *= (0.90 + 0.18 * p_var + 0.12 * (brush - 0.5) - 0.34 * sheet_seam)[:, None]
    col[:] = mix(col, stain, bare)
    ti_rough = np.clip(0.24 + 0.08 * (1.0 - p_var) + 0.06 * (brush - 0.5) + 0.14 * sheet_seam + 0.04 * (n30 - 0.5), 0.14, 0.52)
    rough[:] = rough + (ti_rough - rough) * bare
    metal[:] = np.maximum(metal, bare * (0.92 - 0.25 * sheet_seam))


# --------------------------------------------------------------------------
# The liveries
# --------------------------------------------------------------------------
def first_magnitude(j, tx, col, rough):
    s = painted(tx)
    x, y, z = tx.p.T
    up = above(j, tx, -0.55, 0.45)
    up = np.where(tx.any("fin"), 1.0, up).astype(np.float32)
    # Panel-aligned tonal and roughness breakup so large navy/silver skins catch real sky light.
    cell = np.stack([
        np.floor(z / 0.92 + 0.15),
        np.floor(np.abs(x) / 0.78 + 0.10),
        np.floor(y / 0.55) + 25.0 * (x > 0) + 50.0 * (tx.n[:, 1] > 0),
    ], 1)
    p_tone = ak.value_noise(cell + 0.13, 61).astype(np.float32)
    p_sheen = ak.value_noise(cell + 4.71, 62).astype(np.float32)
    grain = ak.value_noise(tx.p * (85.0, 85.0, 3.5), 63).astype(np.float32)

    navy_base = lin(MIDNIGHT)[None, :] * (0.78 + 0.44 * p_tone + 0.06 * (grain - 0.5))[:, None]
    # Subtle aerospace clearcoat blue shift on select panels.
    navy_base *= np.stack([0.94 + 0.12 * p_sheen, 0.97 + 0.06 * p_sheen, 1.03 - 0.06 * p_sheen], 1)
    silver_base = lin(SILVER)[None, :] * (0.88 + 0.22 * p_tone + 0.08 * (grain - 0.5))[:, None]
    c = mix(silver_base, navy_base, up)

    # Dielectric radar-transparent radome (matte-satin graphite) + metallic titanium latch ring + 4 lightning diverter strips.
    rad = tx.any("fus") & (z > j.radome)
    rad_mask = rad.astype(np.float32)
    c = mix(c, lin(RADOME_COL)[None, :] * (0.94 + 0.12 * (grain - 0.5))[:, None], rad_mask)
    rad_ring = tx.any("fus") & (np.abs(z - j.radome) < 0.022)
    ring_mask = rad_ring.astype(np.float32)
    c = mix(c, lin((142, 146, 152)), ring_mask * 0.85)
    # Four radial lightning-diverter strips along the radome cone (top, bottom, port, starboard).
    nose_c = j.at((0, 2.02, 7.72))
    rad_ang = np.arctan2(y - nose_c[1], x - nose_c[0])
    div_d = np.abs(((rad_ang / (math.pi * 0.5) + 0.5) % 1.0) - 0.5)
    diverter = (rad & (z < j.radome + 1.55) & (z > j.radome + 0.08) & (div_d < 0.022)).astype(np.float32)
    c = mix(c, lin((136, 140, 146)), diverter * 0.85)

    # Brushed titanium leading-edge erosion strips on wings, fins, canards, and stabs.
    lead_surf = tx.any("wing", "stab", "fin") & (tx.n[:, 2] > 0.46)
    lead_mask = (lead_surf * step(0.46, 0.72, tx.n[:, 2])).astype(np.float32)
    c = mix(c, lin((148, 154, 162)), lead_mask * 0.55)

    const_gold = np.zeros(len(up), np.float32)
    for idx, (k, colour) in enumerate(constellation(tx, tx.px, WHITE, WHITE, GOLD)):
        c = mix(c, lin(colour), k)
        if idx == 2:
            const_gold = np.maximum(const_gold, k)

    canard, tip = edges(j, tx, 0.072)
    gold_trim = np.maximum(canard, tip)
    # Crisp dark separation hairline right inside the gold trim.
    canard_in, tip_in = edges(j, tx, 0.088)
    hairline = np.clip(np.maximum(canard_in, tip_in) - gold_trim, 0, 1)
    c = mix(c, lin((6, 10, 24)), hairline * 0.85)
    c = mix(c, lin(GOLD)[None, :] * (0.92 + 0.16 * (grain - 0.5))[:, None], gold_trim)

    gold_all = np.maximum(gold_trim, const_gold)
    col[s] = c[s]
    # Clearcoat satin-metallic navy + brushed satin silver + dielectric radome + mirror-brushed gold trim.
    base_rough = mix(0.28 + 0.07 * (p_sheen - 0.5), 0.22 + 0.09 * (p_sheen - 0.5), up)
    base_rough = mix(base_rough, 0.46, rad_mask)
    base_rough = mix(base_rough, 0.24, np.maximum(ring_mask, diverter))
    base_rough = mix(base_rough, 0.24, lead_mask * 0.7)
    base_rough = mix(base_rough, 0.16, gold_all)
    rough[s] = np.clip(base_rough, 0.13, 0.52)[s]
    plain_parts(tx, col, (32, 40, 66))
    # Return metallic mask: satin-metallic clearcoat navy, brushed silver belly, matte dielectric radome, metallic titanium & gold.
    metal_mask = mix(0.46, 0.28, up)
    metal_mask = mix(metal_mask, 0.04, rad_mask)
    metal_mask = np.maximum(metal_mask, np.maximum(ring_mask, diverter) * 0.85)
    metal_mask = np.maximum(metal_mask, lead_mask * 0.78)
    metal_mask = np.maximum(metal_mask, gold_all * 0.90)
    return (s * metal_mask).astype(np.float32)


def bare_metal(j, tx, col, rough):
    s = painted(tx)
    x, y, z = tx.p.T
    # Every panel is another sheet of metal, rolled another way.
    cell = np.stack([np.floor(z / 1.35 + 0.1), np.floor(np.abs(x) / 1.05), np.floor(y / 0.70) + 30 * (x > 0) + 60 * (tx.n[:, 1] > 0)], 1)
    a = ak.value_noise(cell + 0.001, 81).astype(np.float32)
    grain = ak.value_noise(tx.p * (60.0, 60.0, 2.5), 82).astype(np.float32)
    c = np.tile(lin((166, 169, 172)), (len(x), 1)) * (0.88 + 0.18 * a + 0.10 * (grain - 0.5))[:, None]
    warm = step(0.72, 0.80, ak.value_noise(cell + 7.3, 83).astype(np.float32))
    c = mix(c, c * np.array([1.03, 0.995, 0.94], np.float32), warm)
    # Dull black ahead of the windscreen against glare.
    glare = tx.any("fus") & (tx.n[:, 1] > 0.45) & (z > j.at((0, 0, 6.2))[2]) & (z < j.at((0, 0, 9.0))[2])
    c = mix(c, lin((34, 36, 40)), glare * soft(np.abs(x) - 0.26, tx.px))
    canard, tip = edges(j, tx, 0.050)
    c = mix(c, lin((70, 76, 86)), np.maximum(canard, tip))
    col[s] = c[s]
    rough[s] = 0.30
    plain_parts(tx, col, (120, 124, 128))
    return s * 0.85 * (1 - glare * soft(np.abs(x) - 0.26, tx.px)) * (1 - np.maximum(canard, tip))


ORANGE = (232, 88, 18)


def test_colours(j, tx, col, rough):
    s = painted(tx)
    x, y, z = tx.p.T
    ax = np.abs(x)
    c = np.tile(lin((230, 231, 228)), (len(x), 1))
    on = np.zeros(len(x), np.float32)
    put = lambda k: np.maximum(on, k)  # noqa: E731
    wing = tx.any("wing")
    on = put(wing * soft(4.75 - (ax + 0.30 * (z + 2.6)), tx.px))
    on = put(is_canard(j, tx) * soft(2.75 - ax, tx.px))
    on = put((tx.any("stab") & ~is_canard(j, tx)) * soft(3.25 - ax, tx.px))
    on = put(tx.any("fin") * soft(j.at((0, 4.75, 0))[1] - y, tx.px))
    body = tx.any("fus")
    on = put(body * soft(j.at((0, 0, 7.72))[2] - z, tx.px))
    ring = np.abs(z - j.at((0, 0, -3.15))[2]) - 0.32
    on = put((body & (ax < 2.0)) * soft(ring, tx.px))
    c = mix(c, lin(ORANGE), on)
    glare = body & (tx.n[:, 1] > 0.45) & (z > j.at((0, 0, 6.2))[2])
    c = mix(c, lin((30, 32, 36)), glare * soft(np.maximum(ax - 0.26, z - j.at((0, 0, 9.3))[2]), tx.px))
    col[s] = c[s]
    rough[s] = 0.34
    plain_parts(tx, col, (176, 178, 178))


def matte_black(j, tx, col, rough):
    s = painted(tx)
    c = np.tile(lin((27, 28, 31)), (len(tx.p), 1))
    # The figure is there, but one has to come close to see it.
    for k, colour in constellation(tx, tx.px, (52, 54, 60), (66, 69, 76), (92, 74, 34)):
        c = mix(c, lin(colour), k)
    canard, tip = edges(j, tx, 0.050)
    c = mix(c, lin((56, 58, 64)), np.maximum(canard, tip))
    col[s] = c[s]
    rough[s] = 0.80
    plain_parts(tx, col, (17, 18, 20))


# Paint, colour of the name, of the tail's lettering and of the small print,
# how far the bare metal at the engines shows, and how much wear.
LOOKS = {
    "standard": (first_magnitude, GOLD, WHITE, (150, 158, 176), 1.0, 0.55),
    "metal": (bare_metal, NAVY, (28, 32, 40), (70, 74, 80), 1.0, 0.70),
    "test": (test_colours, NAVY, (24, 28, 40), (110, 114, 118), 1.0, 0.70),
    "black": (matte_black, GOLD, (112, 116, 124), (72, 75, 82), 0.75, 0.60),
}


def markings(j, tpm, colours):
    t = Lettering(j.font, tpm)
    L, R, UP = (0, 1), (0, -1), (1, 1)
    g = j.at
    _, _, tail, small, _, _ = colours
    for face, sx in ((L, 1), (R, -1)):
        t.text("XF-15", g((0, 4.42, -7.20)), 0.25, face, ("fin",), tail)
        t.text("001", g((0, 4.06, -7.12)), 0.20, face, ("fin",), tail)
        t.text("RESCUE", g((0, 2.46, 5.35)), 0.055, face, ("fus",), (200, 168, 40))
        t.text("DANGER\nJET INTAKE", g((0, 1.95, 4.35)), 0.045, face, ("fus",), (190, 50, 44), box=(190, 50, 44))
        t.text("NO STEP", g((sx * 4.7, 0, -4.40)), 0.055, UP, ("wing",), small)
        t.text("EXPERIMENTAL", g((0, 2.30, 6.10)), 0.075, face, ("fus",), small)
    return t.out


def swatch(tx):
    return (np.abs(tx.p[:, 1]) < 0.001) & (np.abs(tx.p[:, 2] - dt.SWATCH_Z) < 0.07) & ~tx.any(*SKIN)


def look_of(name):
    """What `twin_jets_paint.paint` asks for, for one livery."""
    colours = LOOKS[name]
    paint_it, name_colour, _, _, bare, wear = colours

    shine = {}

    def camouflage(j, tx, col, rough):
        shine["skin"] = paint_it(j, tx, col, rough)
        col[tx.any("name")] = lin(name_colour)

    def weather(j, tx, col, rough, metal, noise):
        s = painted(tx)
        if shine["skin"] is not None:
            metal[:] = np.maximum(metal, shine["skin"])
        engines_bare(j, tx, col, rough, metal, noise, bare)
        # Deep in the nozzle there is no sky to mirror. Potato bakes no shade there.
        deep = tx.any("turbine")
        col[deep] = lin((30, 28, 27))
        rough[deep], metal[deep] = 0.95, 0.0
        clean, plain = col.copy(), rough.copy()
        # No second coat of the brown that service jets have there.
        skin = tp.weather(j, tx, col, rough, metal * 0, noise)
        col[s] = mix(clean, col, np.full(len(col), wear, np.float32))[s]
        rough[s] = (plain + (rough - plain) * wear)[s]
        return skin

    def panels(j):
        bolts = [(view, ("fus", "nac") if mat == "fus" else (mat,), fp.rect(a0, a1, b0, b1), 0.0, True) for view, mat, a0, a1, b0, b1 in getattr(j, "bolted", [])]
        cy, cz = j.cg[1], j.cg[2]
        Z = lambda v: v - cz  # noqa: E731
        Y = lambda v: v - cy  # noqa: E731
        # Dedicated structural seams on the canards and richer fin/rudder ribbing.
        canard_segs = []
        for s in (1, -1):
            canard_segs += [
                ((s * 1.62, Z(2.55)), (s * 3.70, Z(0.65))),
                ((s * 1.62, Z(1.70)), (s * 3.70, Z(0.10))),
                ((s * 2.25, Z(2.90)), (s * 2.25, Z(0.65))),
                ((s * 2.95, Z(2.15)), (s * 2.95, Z(0.25))),
            ]
        extra_fin = [
            ((Z(-6.45), Y(2.95)), (Z(-7.72), Y(5.45))),
            ((Z(-7.32), Y(2.95)), (Z(-8.12), Y(5.45))),
            ((Z(-5.60), Y(3.55)), (Z(-8.40), Y(3.55))),
            ((Z(-5.60), Y(4.15)), (Z(-8.40), Y(4.15))),
            ((Z(-5.60), Y(4.75)), (Z(-8.40), Y(4.75))),
        ]
        extra = [
            ("both", ("stab",), canard_segs, 0.0024, True),
            ("side", ("fin",), extra_fin, 0.0022, True),
        ]
        return bolts + extra + tp.panels(j)

    def post_hardware(j, tx, col, rough, metal, H, line, rivet, px, noise):
        P, N = tx.p, tx.n
        x, y, z = P.T
        _, n4, n30 = noise
        skin = painted(tx)
        # Boost 3D normal-map relief on panel bevels & countersunk rivets + taut subtle stressed-skin micro-pillowing.
        H[:] += (-line * 0.0028 - rivet * 0.0015) * skin
        oil = (np.sin(z * 11.0) * np.sin(np.abs(x) * 12.0) * 0.00024).astype(np.float32)
        H[:] += oil * skin * (0.40 + 0.60 * n4)
        # Raised titanium radome latch ring & lightning diverter strips in normal map.
        rad_ring = tx.any("fus") & (np.abs(z - j.radome) < 0.022)
        H[rad_ring] += 0.0018

        # Upgrade outer nozzle petals to brushed metallic Inconel/gunmetal with bright ridge highlights & dark soot grooves.
        for c_src in j.d["nozzles"]:
            c = j.at(c_src)
            rr, an = fp.polar(P, c, 2)
            near = rr < 0.92
            p_out = tx.any("petal") & near
            if p_out.any():
                ph = np.abs(((an / (2 * math.pi) * 15) % 1) - 0.5) * 2.0  # 0 at petal center, 1 at seam valley
                ridge = step(0.68, 0.95, ph)
                brush = ak.value_noise(P * (120.0, 120.0, 6.0), 94).astype(np.float32)
                t_aft = np.clip(1.0 - (z - c[2]) / 1.45, 0.0, 1.0)
                gunmetal = lin((88, 86, 90))[None, :] * (0.85 + 0.28 * brush - 0.35 * ridge)[:, None]
                heat_lip = lin((70, 74, 96))[None, :]
                pet_col = mix(gunmetal, heat_lip, (step(0.55, 0.95, t_aft) * 0.45)[:, None])
                col[p_out] = mix(col[p_out], pet_col[p_out], 0.72)
                metal[p_out] = np.clip(0.90 - 0.30 * ridge[p_out], 0.45, 0.96)
                rough[p_out] = np.clip(0.22 + 0.14 * ridge[p_out] + 0.06 * (brush[p_out] - 0.5), 0.15, 0.48)
                H[p_out] -= (ridge[p_out] * 0.0035).astype(np.float32)
            p_in = tx.any("petal_in") & near
            if p_in.any():
                # Segmented thermal-barrier ceramic liner tiles separated by carbon soot grooves.
                ph = np.abs(((an / (2 * math.pi) * 15) % 1) - 0.5) * 2.0
                grooves = step(0.82, 0.96, ph)
                cer = lin((128, 120, 108))[None, :] * (0.72 + 0.35 * n30 - 0.55 * grooves)[:, None]
                col[p_in] = mix(col[p_in], cer[p_in], 0.65)
                rough[p_in] = np.clip(0.58 + 0.28 * grooves[p_in], 0.45, 0.92)
                metal[p_in] = 0.22
                H[p_in] -= (grooves[p_in] * 0.0030).astype(np.float32)

        # Anodized gunmetal canopy rails & polished helmet/visor.
        fr = tx.any("frame")
        if fr.any():
            col[fr] = lin((46, 50, 58))
            metal[fr] = 0.65
            rough[fr] = 0.26
        hl = tx.any("helmet")
        if hl.any():
            col[hl] = lin((218, 222, 226))
            rough[hl] = 0.18
            metal[hl] = 0.08
        vs = tx.any("visor")
        if vs.any():
            col[vs] = lin((26, 24, 18))
            metal[vs] = 0.88
            rough[vs] = 0.06
        # Darken aft cockpit recess / turtledeck interior behind the ejection seat.
        ck = tx.any("cockpit", "well")
        if ck.any():
            col[ck] = lin((30, 32, 36))
            rough[ck] = 0.78
            metal[ck] = 0.08

    return types.SimpleNamespace(
        RADOME={"xf15": RADOME},
        SCRIPT=SCRIPT,
        SHARP=True,
        SHARP_ORM=True,
        AO_SAMPLES=128,
        camouflage=camouflage,
        weather=weather,
        panels=panels,
        post_hardware=post_hardware,
        markings=lambda j, tpm: markings(j, tpm, colours),
        least_light=sp.least_light,
    )


def speck(j, tx, own_size, colour, potato):
    """The name in Potato's picture, whose texels are 2 cm wide."""
    import altair_external as ax

    size, mask, scale = own_size
    t = Lettering(j.font, scale * size)
    z, y = ax.NAME_AT
    t.text("SORTIE", j.at((0, y, z)), 0.060, (0, 1), ("fus",), (255, 255, 255))
    col, rough = np.zeros((len(tx.p), 3), np.float32), np.zeros(len(tx.p), np.float32)
    for d in t.out:
        d.apply(tx, col, rough)
    img = np.zeros((size, size, 1), np.float32)
    img[mask] = col[:, :1]
    h = size // 2
    k = np.clip(img.reshape(h, 2, h, 2, 1).mean((1, 3)) * 1.5, 0, 1)
    base = lin(potato)
    return np.round(linear_to_srgb(np.clip(base + (lin(colour) - base) * k, 0, 1)) * 255).astype(np.uint8)


def paint(j, uniq, scale, size, preview, log, font):
    """Paints every livery and gives the maps of the first."""
    sample, bake = fp.sample, ak.bake_ao
    seen = {}
    texels = sample(uniq, scale, size)
    texels[0].px = texels[3]

    def baked(p, *args):
        # The light is the same under every paint.
        key = (len(p), float(p.sum()))
        if key not in seen:
            seen[key] = bake(p, *args)
        return seen[key]

    fp.sample, ak.bake_ao = lambda *_: texels, baked
    first = None
    try:
        for name, colours in LOOKS.items():
            log(f"livery {name}")
            maps = tp.paint(j, uniq, scale, size, preview, log, font, look_of(name))
            maps["potato"] = speck(j, texels[0], (size, texels[4], scale), colours[1], maps["potato"])
            if first is None:
                first = maps
            elif LIVERIES_TO:
                os.makedirs(LIVERIES_TO, exist_ok=True)
                high = maps["albedo"]
                if name == "metal":
                    # Alpha says how much of the skin is paint (`aircraft.frag`).
                    shine = Image.fromarray(maps["orm"][..., 2]).resize(high.shape[1::-1], Image.BILINEAR)
                    high = np.dstack([high, 255 - np.asarray(shine)])
                for tier, picture in (("high", high), ("potato", maps["potato"])):
                    Image.fromarray(picture).save(os.path.join(LIVERIES_TO, f"{name}_{tier}.png"), optimize=True)
    finally:
        fp.sample, ak.bake_ao = sample, bake
    return first
