"""Texture painting for the F-22A and F-35A (`stealth_jets_external.py`).

Works like `twin_jets_paint.py`, which does everything that is not listed
here. Panel lines follow the usual places of frames, bays and doors, but are
not a survey of the real aircraft. The squadron markings are invented.
"""

from __future__ import annotations

import numpy as np
from PIL import Image, ImageDraw

import airframe_kit as ak
import f16c_paint as fp
import stealth_jets_detail as dt
import twin_jets_paint as tp
from f16c_paint import SKIN, TURN, Lettering, lin, mix, rect, step
from twin_jets_paint import star

# Federal Standard 595 greys, sRGB 0..255. The coatings look slightly metallic.
SCHEME = {
    # Near 36251 and 36176, with a lighter grey along the edges.
    "f22a": dict(light=(140, 146, 150), dark=(99, 105, 111), edge=(172, 177, 180), radome=(112, 119, 124)),
    # Near 36170 all over; its seams are a little lighter.
    "f35a": dict(light=(101, 107, 111), dark=(94, 100, 104), edge=(120, 126, 129), radome=(92, 98, 102)),
}
RADOME = {"f22a": 8.05, "f35a": 6.95}
SCRIPT = "stealth_jets_external.py"
fp.SURF.update({
    "flapmetal": ((104, 103, 102), 0.46, 0.55, 0.2), "flaptile": ((112, 104, 96), 0.62, 0.25, 0.3),
    "strip": ((158, 170, 136), 0.35, 0.0, 0.0), "slat": ((92, 97, 101), 0.50, 0.2, 0.3), "hydraulic": ((96, 112, 78), 0.45, 0.1, 0.1),
    "bolt": ((99, 105, 111), 0.40, 0.3, 0.0), "seam": ((58, 62, 66), 0.70, 0.0, 0.0),
})
# The normal map is as large as the colours, for crisp seams.
SHARP = True


def markings(j, tpm):
    t = Lettering(j.font, tpm)
    L, R, UP, DN = (0, 1), (0, -1), (1, 1), (1, -1)
    g = j.at
    f22 = j.name == "f22a"
    ink, pale = ((62, 68, 73), (84, 91, 96)) if f22 else ((66, 71, 74), (74, 80, 84))
    for face, sx in ((L, 1), (R, -1)):
        if f22:
            t.text("ST", g((0, 3.62, -5.35)), 0.46, face, ("fin",), ink)
            t.text("AF 05", g((0, 3.10, -5.05)), 0.12, face, ("fin",), ink)
            t.text("022", g((0, 3.10, -5.62)), 0.22, face, ("fin",), ink)
            t.image(star(0.42, ink), g((0, 2.02, 4.55)), 700, face, ("fus",))
            t.text("RESCUE", g((0, 2.50, 5.35)), 0.050, face, ("fus",), (150, 134, 70))
            t.text("U.S. AIR FORCE", g((0, 2.12, 6.55)), 0.09, face, ("fus",), pale)
            t.text("NO STEP", g((sx * 3.4, 0, -3.65)), 0.050, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 5.0, 0, -3.95)), 0.050, UP, ("wing",), pale)
        else:
            t.text("ST", g((0, 3.62, -5.62)), 0.38, face, ("fin",), ink)
            t.text("AF 18", g((0, 3.16, -5.28)), 0.10, face, ("fin",), ink)
            t.text("035", g((0, 3.16, -5.78)), 0.19, face, ("fin",), ink)
            t.image(star(0.34, ink), g((0, 1.70, 4.95)), 700, face, ("fus",))
            t.text("RESCUE", g((0, 2.06, 4.85)), 0.045, face, ("fus",), (150, 134, 70))
            t.text("U.S. AIR FORCE", g((0, 1.86, 5.95)), 0.07, face, ("fus",), pale)
            t.text("NO STEP", g((sx * 2.9, 0, -2.75)), 0.045, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 4.0, 0, -2.95)), 0.045, UP, ("wing",), pale)
        tri = Image.new("RGBA", (190, 170), (0, 0, 0, 0))
        d = ImageDraw.Draw(tri)
        d.polygon([(2, 2), (188, 2), (95, 168)], fill=(120, 60, 56, 255))
        d.polygon([(42, 24), (148, 24), (95, 118)], fill=(150, 154, 156, 255))
        t.image(tri, g((0, 2.42, 4.85) if f22 else (0, 2.02, 4.35)), 1300, face, ("fus",))
    x, z = (4.35, -2.55) if f22 else (3.75, -2.35)
    t.image(star(0.62 if f22 else 0.46, ink), g((x, 0, z)), 700, UP, ("wing",))
    t.image(star(0.62 if f22 else 0.46, ink), g((-x, 0, z)), 700, DN, ("wing",))
    return t.out


def saw(x0, x1, z, teeth, depth):
    """A toothed seam across the body, as on doors that must not reflect."""
    xs = np.linspace(x0, x1, 2 * teeth + 1)
    zs = [z + depth * (i % 2) for i in range(len(xs))]
    return [((xs[i], zs[i]), (xs[i + 1], zs[i + 1])) for i in range(len(xs) - 1)]


def panels(j):
    cy, cz = j.cg[1], j.cg[2]
    f22 = j.name == "f22a"
    Z = lambda v: v - cz  # noqa: E731
    Y = lambda v: v - cy  # noqa: E731
    if f22:
        frames, stringers, y0, y1 = [7.2, 6.2, 3.55, 2.75, 1.55, 0.35, -0.80, -2.80, -4.0, -5.2, -6.1], (1.62, 2.12), 1.0, 3.2
        across = [5.05, 1.55, 0.35, -2.80, -4.0, -5.2]
    else:
        frames, stringers, y0, y1 = [6.4, 3.70, 2.6, 1.55, 0.45, -0.75, -2.05, -3.3, -4.4], (1.52, 2.20), 0.8, 3.1
        across = [1.75, 0.45, -2.05, -3.3, -4.4]
    side = [((Z(z), Y(y0)), (Z(z), Y(y1))) for z in frames] + [((Z(frames[0]), Y(y)), (Z(frames[-1]), Y(y))) for y in stringers]
    boxes = []
    for i, (a, b) in enumerate(zip(frames[1:-1], frames[2:])):
        y = stringers[i % 2] + 0.10
        boxes += rect(Z(a - 0.22), Z(min(b + 0.34, a - 0.50)), Y(y), Y(y + 0.20))
    top, below = [], []
    for z in across:
        for s in (1, -1):
            top += saw(s * 0.02, s * 1.35, Z(z), 3, 0.16)
            below += saw(s * 0.02, s * 1.0, Z(z), 2, 0.12) if z < -2.9 or z > 2.6 else []
    top += [((s * x, Z(across[0])), (s * x, Z(across[-1]))) for x in (0.46, 1.05) for s in (1, -1)]
    for i, z in enumerate(across[1:-1]):
        for s in (1, -1):
            top += rect(s * 0.58, s * 0.92, Z(z - 0.25), Z(z - 0.72 - 0.1 * (i % 2)))
    wing, wing_box, tail = [], [], []
    for s in (1, -1):
        if f22:
            for a, b in (((2.2, -1.5), (6.4, -3.85)), ((2.2, -2.9), (6.2, -4.15)), ((2.2, -4.25), (5.8, -4.35))):
                wing.append(((s * a[0], Z(a[1])), (s * b[0], Z(b[1]))))
            for x in (2.75, 3.6, 4.45, 5.4):
                wing.append(((s * x, Z(0.2 - (x - 2.8) * 0.80)), (s * x, Z(-4.3))))
            for x, z in ((3.15, -1.45), (4.0, -2.35), (3.1, -3.4), (4.9, -3.45)):
                wing_box += rect(s * (x - 0.18), s * (x + 0.18), Z(z + 0.12), Z(z - 0.12))
            tail += [((s * 1.9, Z(-6.0)), (s * 3.9, Z(-7.6))), ((s * 1.9, Z(-8.2)), (s * 3.9, Z(-8.2))), ((s * 2.7, Z(-5.6)), (s * 2.7, Z(-9.0)))]
        else:
            for a, b in (((1.9, -1.25), (5.0, -2.75)), ((1.9, -2.35), (5.0, -3.0)), ((1.9, -3.2), (4.9, -3.25))):
                wing.append(((s * a[0], Z(a[1])), (s * b[0], Z(b[1]))))
            for x in (2.35, 3.1, 3.9, 4.6):
                wing.append(((s * x, Z(-0.6 - (x - 2.36) * 0.63)), (s * x, Z(-3.5))))
            for x, z in ((2.7, -1.75), (3.5, -2.35), (2.7, -2.95)):
                wing_box += rect(s * (x - 0.15), s * (x + 0.15), Z(z + 0.10), Z(z - 0.10))
            tail += [((s * 1.5, Z(-5.6)), (s * 3.5, Z(-6.9))), ((s * 1.5, Z(-7.2)), (s * 3.5, Z(-7.2))), ((s * 2.4, Z(-5.4)), (s * 2.4, Z(-7.6)))]
    if f22:
        fin = [((Z(-4.5), Y(2.6)), (Z(-5.6), Y(5.0))), ((Z(-5.35), Y(2.6)), (Z(-6.0), Y(5.0)))] + [((Z(-3.9), Y(y)), (Z(-6.6), Y(y))) for y in (3.0, 4.1, 4.75)]
    else:
        fin = [((Z(-4.6), Y(2.4)), (Z(-6.1), Y(4.3))), ((Z(-5.35), Y(2.4)), (Z(-6.35), Y(4.3)))] + [((Z(-4.0), Y(y)), (Z(-6.6), Y(y))) for y in (2.75, 3.45, 4.05)]
    body, w = ("fus", "nac"), 0.0034 if f22 else 0.0036
    # Bolt rows on both sides of the edge of each access panel.
    bolts = [(view, ("fus", "nac") if mat == "fus" else (mat,), rect(a0, a1, b0, b1), 0.0, True) for view, mat, a0, a1, b0, b1 in j.bolted]
    return bolts + [
        ("side", body, side, w, False), ("side", body, boxes, w, False), ("top", body, top, w, False), ("bottom", body, below, w, False),
        ("both", ("wing",), wing, w, False), ("both", ("wing",), wing_box, w, False), ("side", ("fin",), fin, w, False), ("both", ("stab",), tail, w, False),
    ]


def least_light(tx):
    """The wing skins run a little way under the body's, which would bake into
    scribbles along the roots."""
    low = 0.94 * tx.any("wing")
    # Weapon doors are shut while the light is baked, which would leave the
    # bays and the doors' inner sides black once they open.
    low = np.maximum(low, 0.42 * tx.any("bay"))
    low = np.maximum(low, 0.70 * tx.any("door_in"))
    swatch = (np.abs(tx.p[:, 1]) < 0.001) & (np.abs(tx.p[:, 2] - dt.SWATCH_Z) < 0.07) & ~tx.any(*SKIN)
    for name, light in (("bay", 0.60), ("white", 0.75), ("black", 0.75), ("steel", 0.80), ("rubber", 0.80), ("hydraulic", 0.80)):
        low = np.where(swatch, np.where(tx.any(name), light, np.maximum(low, 0.70)), low)
    return low.astype(np.float32)


def near_line(a, b, lo, hi, x, z):
    """Distance from the line through a and b, both (x, z), where lo < x < hi."""
    d = np.array([b[0] - a[0], b[1] - a[1]])
    d = d / np.linalg.norm(d)
    r = np.abs((np.abs(x) - a[0]) * d[1] - (z - a[1]) * d[0])
    return np.where((np.abs(x) > lo) & (np.abs(x) < hi), r, 9.0)


def camouflage(j, tx, col, rough):
    s, (x, y, z), n = SCHEME[j.name], tx.p.T, tx.n
    g, cy = j.cg[2], j.cg[1]
    light, dark, edge = (np.tile(lin(s[k]), (len(x), 1)) for k in ("light", "dark", "edge"))
    skin = tx.any("fus", "nac", "wing", "fin", "stab", "rail", "antenna")
    q = tx.p @ TURN * 0.36
    field = ak.value_noise(q + (1.7, 4.3, 2.1), 61).astype(np.float32) + 0.20 * ak.value_noise(q * 2.9, 62).astype(np.float32)
    f22 = j.name == "f22a"
    if f22:
        # Large soft patches of the darker grey, above only.
        patch = step(0.58, 0.63, field) * np.where(tx.any("fin"), 1.0, step(-0.25, 0.0, n[:, 1]))
    else:
        patch = step(0.50, 0.72, field)
    col[tx.any("seam", "bolt")] = lin(s["dark"])
    c = mix(light, dark, patch)
    # Coated edges of the wings and tails.
    if f22:
        lines = [((2.10, 0.82), (6.78, -3.29), 2.2, 6.9, 0.18), ((1.45, -5.0), (4.0, -6.9), 1.6, 3.9, 0.11),
                 ((2.63, -5.92), (5.87, -5.33), 2.5, 6.2, 0.13)]
    else:
        lines = [((2.20, 0.0), (5.35, -2.18), 2.1, 5.4, 0.12), ((1.45, -4.75), (3.5, -6.15), 1.6, 3.6, 0.09)]
    flat = tx.any("wing", "stab")
    strip = sum(flat * step(w + 0.01, w - 0.01, near_line((a[0], a[1] - g), (b[0], b[1] - g), lo, hi, x, z)) for a, b, lo, hi, w in lines)
    tip = 6.62 if f22 else 5.22
    strip = np.maximum(strip, tx.any("wing") * step(tip - 0.01, tip + 0.01, np.abs(x)))
    fin_top = (4.95 if f22 else 4.24) - cy
    strip = np.maximum(strip, tx.any("fin") * step(fin_top - 0.01, fin_top + 0.01, y))
    c = mix(c, edge, np.clip(strip, 0, 1).astype(np.float32))
    col[skin] = c[skin]
    nose = tx.any("fus") & (z > j.radome)
    col[nose] = lin(s["radome"])
    rough[skin] = 0.46 if f22 else 0.52
    # Pale green formation lights.
    if f22:
        glow = (tx.any("fus") & (np.abs(z - (6.0 - g)) < 0.30) & (np.abs(y - (2.02 - cy)) < 0.030) & (np.abs(n[:, 0]) > 0.4)) | (
            tx.any("fin") & (np.abs(y - (4.40 - cy)) < 0.24) & (np.abs(z - (-5.42 - g) + 0.45 * (y - (4.40 - cy))) < 0.028))
    else:
        glow = (tx.any("fus") & (np.abs(z - (5.55 - g)) < 0.24) & (np.abs(y - (1.94 - cy)) < 0.024) & (np.abs(n[:, 0]) > 0.4)) | (
            tx.any("fin") & (np.abs(y - (3.95 - cy)) < 0.17) & (np.abs(z - (-6.00 - g) + 0.75 * (y - (3.95 - cy))) < 0.024))
    col[glow] = lin((158, 170, 136))
    seams(j, tx, col, edge)
    metal_flaps(j, tx, col, rough)


def seams(j, tx, col, edge):
    """Tape over the F-35's seams reads as broad pale lines."""
    if j.name != "f35a":
        return
    wide = [(v, c, segs, 0.022, False) for v, c, segs, w, _ in panels(j) if w]
    line, _ = fp.panel_lines(tx, wide, np.full(len(tx.p), 0.004, np.float32))
    tape = np.clip(line, 0, 1) * tx.any(*SKIN) * 0.55
    col[:] = mix(col, edge, tape)


def metal_flaps(j, tx, col, rough):
    """Heat stains on the F-22's square nozzles, deepest at the lip."""
    s = tx.any("flapmetal")
    if not s.any():
        return
    x, y, z = tx.p.T
    front, lip = j.at((0, 0, -6.27))[2], j.at((0, 0, -7.65))[2]
    t = np.clip((front - z) / (front - lip), 0, 1)
    n4 = ak.value_noise(tx.p * (4.0, 4.0, 1.2), 63).astype(np.float32)
    u = np.clip(t + 0.3 * (n4 - 0.5), 0, 1)
    tint = np.stack([np.interp(u, (0.0, 0.4, 0.75, 1.0), k) for k in ((1.0, 1.04, 0.86, 0.66), (1.0, 0.98, 0.82, 0.62), (1.0, 0.92, 0.84, 0.62))], 1)
    ribs = step(0.010, 0.004, np.abs((z / 0.23) % 1 - 0.5) * 0.23)
    c = np.abs(x) - j.d["nozzles"][0][0]
    inside = s & (np.abs(c) < 0.47) & (np.abs(y - j.at((0, 1.85, 0))[1]) < 0.22)
    col[s] = (col * tint * (1 - 0.25 * ribs[:, None]))[s]
    col[inside] *= 0.55
    rough[inside] = 0.75


def paint(j, uniq, scale, size, preview, log, font):
    import stealth_jets_paint as here

    return tp.paint(j, uniq, scale, size, preview, log, font, here)
