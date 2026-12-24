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

MIDNIGHT, SILVER, GOLD, WHITE = (15, 24, 54), (188, 193, 198), (212, 160, 44), (236, 239, 242)
NAVY = (18, 26, 52)
fp.SURF["name"] = (GOLD, 0.30, 0.0, 0.0)
# Sides of the nozzle's petals: scorched metal on every livery.
fp.SURF["petal_side"] = ((50, 47, 45), 0.60, 0.4, 0.0)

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


def above(tx, y0, y1):
    """1 on upper sides, 0 on lower ones, fading down the body's flanks."""
    y, n = tx.p[:, 1], tx.n[:, 1]
    flank = step(y0, y1, y + 0.10 * (ak.value_noise(tx.p * 0.8, 5).astype(np.float32) - 0.5))
    body = np.clip(flank + step(0.55, 0.95, n) * 0.6, 0, 1) * step(-0.75, -0.25, n)
    return np.where(tx.any("wing", "stab"), step(-0.10, 0.02, n), body).astype(np.float32)


def painted(tx):
    return tx.any("fus", "nac", "wing", "fin", "stab", "antenna", "rail")


def plain_parts(tx, col, skin_dark):
    """Fittings that should match the paint round them."""
    col[tx.any("bolt", "seam")] = lin(skin_dark)


def engines_bare(j, tx, col, rough, metal, noise, amount=1.0):
    """Unpainted titanium round the engines, stained straw and blue."""
    x, y, z = tx.p.T
    n1, n4, n30 = noise
    c = j.at(j.d["nozzles"][0])
    near = step(1.20, 1.05, np.hypot(np.abs(x) - c[0], y - c[1]))
    body = tx.any("fus", "nac") * near
    # The paint ends in saw teeth, along panels.
    front = c[2] + 3.05 + 0.10 * np.abs((np.arctan2(y - c[1], np.abs(x) - c[0]) / (2 * math.pi) * 14) % 1 - 0.5)
    bare = body * soft(z - front, tx.px) * amount
    t = np.clip((front - z) / 2.4, 0, 1)
    u = np.clip(t + 0.34 * (n4 - 0.5) + 0.22 * (n1 - 0.5), 0, 1)
    shades = [(150, 148, 144), (168, 158, 134), (178, 150, 92), (140, 104, 104), (82, 92, 136), (96, 120, 150), (120, 118, 116)]
    at = np.array([0.0, 0.22, 0.42, 0.56, 0.70, 0.86, 1.0])
    stain = np.stack([np.interp(u, at, lin(np.array(shades))[:, k]) for k in range(3)], 1).astype(np.float32)
    # Bands along frames, where the skin is held cooler.
    band = step(0.05, 0.015, np.abs((z / 0.62) % 1 - 0.5) * 0.62)
    stain *= (1 - 0.16 * band + 0.10 * (n30 - 0.5))[:, None]
    col[:] = mix(col, stain, bare)
    rough[:] = rough + (0.36 - rough) * bare
    metal[:] = np.maximum(metal, bare * 0.70)


# --------------------------------------------------------------------------
# The liveries
# --------------------------------------------------------------------------
def first_magnitude(j, tx, col, rough):
    s = painted(tx)
    up = above(tx, -0.55, 0.45)
    up = np.where(tx.any("fin"), 1.0, up).astype(np.float32)
    c = mix(np.tile(lin(SILVER), (len(up), 1)), lin(MIDNIGHT), up)
    for k, colour in constellation(tx, tx.px, WHITE, WHITE, GOLD):
        c = mix(c, lin(colour), k)
    canard, tip = edges(j, tx, 0.085)
    c = mix(c, lin(GOLD), np.maximum(canard, tip))
    col[s] = c[s]
    rough[s] = 0.34
    plain_parts(tx, col, (40, 48, 74))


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
        return bolts + tp.panels(j)

    return types.SimpleNamespace(
        RADOME={"xf15": RADOME}, SCRIPT=SCRIPT, SHARP=True, camouflage=camouflage, weather=weather, panels=panels,
        markings=lambda j, tpm: markings(j, tpm, colours), least_light=sp.least_light,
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
