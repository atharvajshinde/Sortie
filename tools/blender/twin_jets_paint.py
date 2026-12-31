"""Texture painting for the F-15C and F/A-18C (`twin_jets_external.py`).

Paint, panel lines and wear are functions of the position on the airframe, as
in `f16c_paint.py`, whose helpers do most of the work. Panel lines follow the
usual places of frames, spars and access doors, but are not a survey of the
real aircraft. The squadron markings are invented.
"""

from __future__ import annotations

import math
import sys

import numpy as np
from PIL import Image, ImageDraw

import airframe_kit as ak
import f16c_paint as fp
from f16c_paint import SKIN, TURN, Lettering, lin, mix, polar, rect, step

# Federal Standard 595 greys, sRGB 0..255.
SCHEME = {
    # 36251 and 36176, the two greys of the "Mod Eagle" scheme.
    "f15c": dict(light=(136, 143, 147), dark=(104, 112, 118), below=(136, 143, 147), radome=(118, 124, 128)),
    # 36320 above and 36375 below.
    "fa18c": dict(light=(122, 130, 137), dark=(122, 130, 137), below=(152, 158, 162), radome=(138, 144, 149)),
}
INK = (66, 72, 77)
RADOME = {"f15c": 7.72, "fa18c": 6.85}
SCRIPT = "twin_jets_external.py"


def star(height, colour=INK):
    """Low-visibility national insignia: outline of star, disc and bars."""
    k = 700 * height
    w, h = int(k * 1.9 * 1.05), int(k * 1.05)
    im = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    c, r, ink = (w / 2, h / 2), k / 2, (*colour, 255)
    d.rectangle((c[0] - 1.9 * r, c[1] - 0.25 * r, c[0] + 1.9 * r, c[1] + 0.25 * r), outline=ink, width=max(2, int(0.07 * r)))
    d.line((c[0] - 1.9 * r, c[1], c[0] + 1.9 * r, c[1]), fill=ink, width=max(2, int(0.13 * r)))
    d.ellipse((c[0] - r, c[1] - r, c[0] + r, c[1] + r), fill=ink)
    pts = []
    for i in range(10):
        a, q = -math.pi / 2 + i * math.pi / 5, r * (0.93 if i % 2 == 0 else 0.355)
        pts.append((c[0] + q * math.cos(a), c[1] + q * math.sin(a)))
    d.polygon(pts, fill=(0, 0, 0, 0))
    return im


def markings(j, tpm):
    t = Lettering(j.font, tpm)
    L, R, UP, DN = (0, 1), (0, -1), (1, 1), (1, -1)
    g = j.at
    f15 = j.name == "f15c"
    amber, red, pale = (200, 168, 40), (165, 36, 32), (92, 99, 104)
    for face, sx in ((L, 1), (R, -1)):
        if f15:
            t.text("ST", g((0, 4.16, -7.10)), 0.46, face, ("fin",))
            t.text("AF 84", g((0, 3.52, -6.62)), 0.13, face, ("fin",))
            t.text("017", g((0, 3.52, -7.30)), 0.24, face, ("fin",))
            t.image(star(0.46), g((0, 2.12, 5.05)), 700, face, ("fus",))
            t.text("RESCUE", g((0, 2.62, 4.55)), 0.055, face, ("fus",), amber)
            t.text("U.S. AIR FORCE", g((0, 2.46, 5.70)), 0.10, face, ("fus",), pale)
            t.text("DANGER\nJET INTAKE", g((0, 1.85, 4.25)), 0.045, face, ("fus",), red, box=red)
            t.text("NO STEP", g((sx * 3.4, 0, -4.25)), 0.055, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 5.0, 0, -4.85)), 0.055, UP, ("wing",), pale)
        else:
            t.text("204", g((0, 2.12, 5.45)), 0.30, face, ("fus",))
            t.text("ST", g((0, 3.62, -5.05)), 0.44, face, ("fin",))
            t.text("VFA-20", g((0, 3.02, -4.85)), 0.11, face, ("fin",))
            t.text("NAVY", g((0, 1.72, -4.05)), 0.26, face, ("nac", "fus"))
            t.image(star(0.42), g((0, 1.92, 1.05)), 700, face, ("fus",))
            t.text("RESCUE", g((0, 2.32, 3.95)), 0.050, face, ("fus",), amber)
            t.text("DANGER\nJET INTAKE", g((0, 1.70, -0.55)), 0.040, face, ("nac",), red, box=red)
            t.text("NO STEP", g((sx * 3.0, 0, -2.75)), 0.050, UP, ("wing",), pale)
            t.text("NO STEP", g((sx * 4.6, 0, -3.05)), 0.050, UP, ("wing",), pale)
        tri = Image.new("RGBA", (190, 170), (0, 0, 0, 0))
        d = ImageDraw.Draw(tri)
        d.polygon([(2, 2), (188, 2), (95, 168)], fill=(170, 34, 30, 255))
        d.polygon([(42, 24), (148, 24), (95, 118)], fill=(226, 226, 222, 255))
        t.image(tri, g((0, 2.50 if f15 else 2.36, 3.95 if f15 else 2.75)), 1100, face, ("fus",))
    x, z = (4.75, -3.55) if f15 else (4.35, -2.35)
    t.image(star(0.72 if f15 else 0.55), g((x, 0, z)), 700, UP, ("wing",))
    t.image(star(0.72 if f15 else 0.55), g((-x, 0, z)), 700, DN, ("wing",))
    return t.out


def least_light(tx):
    """Lower limit of the baked occlusion; none here."""
    return np.zeros(len(tx.p), np.float32)


def panels(j):
    """(view, classes, segments, half width in metres, rivets), as `panel_plan`."""
    cy, cz = j.cg[1], j.cg[2]
    f15 = j.name in ("f15c", "xf15")
    Z = lambda v: v - cz  # noqa: E731
    Y = lambda v: v - cy  # noqa: E731
    if f15:
        frames = [7.9, 6.9, 6.05, 5.1, 4.2, 3.4, 2.55, 1.75, 0.9, 0.1, -0.8, -1.7, -2.6, -3.5, -4.4, -5.2, -5.9]
        stringers, y0, y1 = (1.86, 2.12, 2.44), 1.4, 3.4
    else:
        frames = [7.0, 6.2, 5.3, 4.4, 3.5, 2.7, 1.9, 1.1, 0.3, -0.5, -1.3, -2.1, -2.9, -3.7, -4.5, -5.3, -6.1]
        stringers, y0, y1 = (1.52, 1.80, 2.16), 1.1, 3.2
    ends = (frames[0], frames[-1])
    side = [((Z(z), Y(y0)), (Z(z), Y(y1))) for z in frames] + [((Z(ends[0]), Y(y)), (Z(ends[1]), Y(y))) for y in stringers]
    boxes = []
    for i, (a, b) in enumerate(zip(frames[1:-1], frames[2:])):
        y = stringers[i % 3] + 0.05
        boxes += rect(Z(a - 0.14), Z(b + 0.20), Y(y), Y(y + 0.15 + 0.03 * (i % 2)))
    across = [((-1.5, Z(z)), (1.5, Z(z))) for z in frames]
    along = [((s * x, Z(ends[0])), (s * x, Z(ends[1]))) for x in (0.24, 0.62, 1.10) for s in (1, -1)]
    lids = []
    for i, (a, b) in enumerate(zip(frames[2:-1], frames[3:])):
        x = (0.30, 0.70, 0.0)[i % 3]
        for s in (1, -1):
            lids += rect(s * x + 0.03, s * (x + 0.24) - 0.03 * s, Z(a - 0.18), Z(b + 0.16))
    wing, wing_box, tail = [], [], []
    for s in (1, -1):
        if f15:
            for a, b in (((1.55, 0.35), (6.2, -4.05)), ((1.55, -1.1), (6.2, -4.45)), ((1.55, -2.6), (6.1, -4.75)), ((1.55, -3.9), (5.9, -5.05))):
                wing.append(((s * a[0], Z(a[1])), (s * b[0], Z(b[1]))))
            for x in (2.15, 2.98, 3.98, 4.9, 5.7):
                wing.append(((s * x, Z(1.35 - (x - 1.0) * 0.96)), (s * x, Z(-4.7))))
            for x, z in ((2.55, -0.9), (3.45, -2.0), (4.4, -3.0), (2.55, -3.2)):
                wing_box += rect(s * (x - 0.17), s * (x + 0.17), Z(z + 0.13), Z(z - 0.13))
            tail += [((s * 2.1, Z(-6.9)), (s * 4.2, Z(-8.9))), ((s * 2.1, Z(-8.8)), (s * 4.2, Z(-9.4))), ((s * 2.88, Z(-6.8)), (s * 2.88, Z(-9.7))), ((s * 3.5, Z(-7.4)), (s * 3.5, Z(-9.7)))]
        else:
            for a, b in (((1.3, -1.35), (5.6, -2.95)), ((1.3, -2.0), (5.6, -3.12)), ((1.3, -2.6), (5.6, -3.27))):
                wing.append(((s * a[0], Z(a[1])), (s * b[0], Z(b[1]))))
            for x in (1.95, 2.55, 3.15, 4.35, 5.0):
                wing.append(((s * x, Z(-0.80 - (x - 1.6) * 0.46)), (s * x, Z(-3.2))))
            for x, z in ((2.25, -1.85), (2.85, -2.35), (4.65, -2.80)):
                wing_box += rect(s * (x - 0.15), s * (x + 0.15), Z(z + 0.11), Z(z - 0.11))
            tail += [((s * 1.1, Z(-5.6)), (s * 2.9, Z(-7.5))), ((s * 1.1, Z(-7.2)), (s * 2.9, Z(-8.1))), ((s * 1.7, Z(-5.4)), (s * 1.7, Z(-8.4))), ((s * 2.35, Z(-6.2)), (s * 2.35, Z(-8.4)))]
    if f15:
        fin = [((Z(-6.05), Y(2.9)), (Z(-7.55), Y(5.5))), ((Z(-6.9), Y(2.9)), (Z(-7.9), Y(5.5)))] + [((Z(-5.6), Y(y)), (Z(-8.4), Y(y))) for y in (3.25, 3.85, 4.45, 5.05)]
    else:
        fin = [((Z(-3.9), Y(2.4)), (Z(-5.6), Y(4.6))), ((Z(-4.7), Y(2.4)), (Z(-5.95), Y(4.6)))] + [((Z(-3.0), Y(y)), (Z(-6.5), Y(y))) for y in (2.75, 3.25, 3.75, 4.25)]
    body = ("fus", "nac")
    return [
        ("side", body, side, 0.0022, True), ("side", body, boxes, 0.0026, True),
        ("top", body, across + along, 0.0022, True), ("bottom", body, across + along, 0.0022, True),
        ("top", body, lids, 0.0026, True), ("bottom", body, lids, 0.0026, True),
        ("both", ("wing",), wing, 0.0022, True), ("both", ("wing",), wing_box, 0.0024, True),
        ("side", ("fin",), fin, 0.0022, True), ("both", ("stab",), tail, 0.0022, True),
    ]


def camouflage(j, tx, col, rough):
    s, (x, y, z) = SCHEME[j.name], tx.p.T
    n = tx.n
    light, dark, below = (np.tile(lin(s[k]), (len(x), 1)) for k in ("light", "dark", "below"))
    skin = tx.any("fus", "nac", "wing", "fin", "stab", "rail", "tankfin", "antenna")
    if j.name == "f15c":
        # Large soft-edged patches of the darker grey, above and on the fins.
        q = tx.p @ TURN * 0.42
        field = ak.value_noise(q + (3.7, 1.3, 8.1), 51).astype(np.float32) + 0.22 * ak.value_noise(q * 2.7, 52).astype(np.float32)
        patch = step(0.585, 0.635, field) * np.where(tx.any("fin"), 1.0, step(-0.25, -0.05, n[:, 1]))
        c = mix(light, dark, patch)
    else:
        wob = (ak.value_noise(tx.p * 1.6, 5).astype(np.float32) - 0.5) * 0.10
        low = np.where(tx.any("wing", "stab"), n[:, 1] < -0.02, step(-0.04, 0.04, -(y + 0.10) + wob) * (n[:, 1] < 0.4))
        c = mix(light, below, np.where(tx.any("fin"), 0.35, low).astype(np.float32))
    col[skin] = c[skin]
    nose = tx.any("fus") & (z > j.radome)
    col[nose] = lin(s["radome"])
    rough[nose] = 0.48


def hardware(j, tx, col, rough, metal, H, px, n4, n30):
    """Tyres, hubs, bays, nozzles and crew."""
    P, N = tx.p, tx.n
    x, y, z = P.T
    for c, r in j.wheels:
        near = np.linalg.norm(P - c, axis=1) < r * 1.3
        rr, an = polar(P, c, 0)
        s = tx.any("tyre") & near
        col[s] *= (0.85 + 0.5 * n30[s] * (rr[s] > r * 0.96) + 0.25 * n4[s])[:, None]
        col[s & (np.abs(rr / r - 0.90) < 0.012)] *= 1.5
        s = tx.any("hub") & near
        ph = (an / (2 * math.pi) * 9) % 1 - 0.5
        hole = s & (np.hypot((rr / r - 0.385) / 0.075, ph * 2 * math.pi / 9 * 0.385 / 0.055) < 1)
        col[hole], rough[hole] = lin((22, 22, 23)), 0.9
        col[s] *= (1 - 0.30 * n4[s])[:, None]
    s = tx.any("door_in")
    rib = step(0.018, 0.010, np.minimum(np.abs((z / 0.23) % 1 - 0.5) * 0.23, np.abs(((np.abs(x) + np.abs(y) * 0.6) / 0.17) % 1 - 0.5) * 0.17)) * s
    H += rib * 0.006
    col *= (1 - 0.10 * s * (1 - rib))[:, None]
    # The intake falls into darkness towards the engine face.
    s = tx.any("duct")
    front = j.at((0, 0, j.d["duct_front"]))[2]
    col[s] *= (0.04 + 0.86 * step(-2.6, 0.0, z[s] - front))[:, None]
    # Petals that are parts of their own need no painted seams.
    moving = any(n.startswith("nozzle_petal_") for n in j.m.nodes)
    for c in j.d["nozzles"]:
        c = j.at(c)
        rr, an = polar(P, c, 2)
        near = rr < 0.9
        s = tx.any("turbine") & near
        col[s] *= (0.25 + 0.75 * ((an[s] / (2 * math.pi) * 40) % 1))[:, None]
        if moving:
            # Wide petals let one see in, and Potato has no shade in there.
            col[s] *= 0.35
        # Overlapping petals, straw to blue heat tint towards the lip.
        s = tx.any("petal") & near
        t = np.clip(1 - (z - c[2]) / 1.1, 0, 1)
        u = np.clip(t + 0.22 * (n4 - 0.5), 0, 1)
        tint = np.stack([np.interp(u, (0.0, 0.30, 0.55, 0.75, 1.0), k) for k in ((1.0, 1.10, 1.02, 0.78, 0.80), (1.0, 1.02, 0.88, 0.80, 0.76), (1.0, 0.86, 0.86, 1.02, 0.72))], 1)
        gap = np.abs((an / (2 * math.pi) * 15) % 1 - 0.5) * 2 * math.pi / 15 * rr
        seam = step(0.014, 0.006, gap) * (t > 0.02) * (not moving)
        col[s] = (col * tint * (1.10 - 0.35 * t[:, None]) * (0.84 + 0.32 * n30[:, None]) * (1 - 0.55 * seam[:, None]))[s]
        H[s] -= (seam[s] * 0.004).astype(np.float32)
        # Soot and bare metal on the hot side.
        s = tx.any("petal_in") & near
        col[s] *= (0.62 + 0.45 * n30[s] + 0.30 * step(0.35, 1.0, t[s]))[:, None]
        s = tx.any("petal") & near
        inside = s & (np.einsum("ij,ij->i", N, P - c) < -0.02) & (np.abs(N[:, 2]) < 0.8)
        col[inside], metal[inside], rough[inside] = lin((62, 54, 48)), 0.3, 0.7
    s = tx.any("liner")
    ringy = np.abs((z / 0.055) % 1 - 0.5) * 0.055
    col[s] *= ((0.75 + 0.5 * n4[s]) * (0.45 + 0.75 * step(0.016, 0.004, ringy[s])))[:, None]
    s = tx.any("vest")
    pocket = np.maximum(np.abs(((x + 0.045) / 0.09) % 1 - 0.5), np.abs((y / 0.10) % 1 - 0.5))
    H[s] += (step(0.46, 0.40, pocket)[s] * 0.006).astype(np.float32)
    s = tx.any("suit", "glove", "vest")
    col[s] *= (0.80 + 0.40 * n4[s])[:, None]
    if j.d["tip"] is not None:
        tip = j.at(j.d["tip"])
        rr, _ = polar(P, tip, 2)
        body = tx.any("msl") & (rr < 0.068)
        for along, wd, c in ((2.01, 0.025, (170, 130, 40)), (1.83, 0.025, (120, 60, 36)), (0.91, 0.010, (70, 72, 74)), (2.45, 0.008, (60, 62, 64))):
            col[body & (np.abs(z - tip[2] - along) < wd)] = lin(c)


def weather(j, tx, col, rough, metal, noise):
    """Uneven tone, streaks, belly dirt, soot and rubbed walkways."""
    P, N = tx.p, tx.n
    x, y, z = P.T
    n1, n4, n30 = noise
    skin = tx.any(*SKIN)
    tone = 1 + skin * ((n1 - 0.5) * 0.15 + (n4 - 0.5) * 0.09 + (n30 - 0.5) * 0.05)
    cell = np.stack([np.floor(z / 0.86 + 0.02), np.floor(np.abs(x) / 0.58), np.floor(y / 0.42)], 1)
    tone += skin * (ak.value_noise(cell + 0.001, 7).astype(np.float32) - 0.5) * 0.07
    patch = np.stack([np.floor(z / 0.37 + 0.3), np.floor(np.abs(x) / 0.29 + 0.6), np.floor(y / 0.21) + 40 * (x > 0)], 1)
    pick = ak.value_noise(patch + 0.001, 71).astype(np.float32)
    tone += skin * ((pick > 0.93) * 0.10 - (pick < 0.07) * 0.09)
    streak = ak.value_noise(P * (15.0, 15.0, 0.9), 11).astype(np.float32)
    grime = step(0.60, 0.95, streak) * 0.16 * (1 - np.abs(N[:, 2]))
    body = tx.any("fus", "nac")
    down = ak.value_noise(P * (9.0, 1.2, 9.0), 12).astype(np.float32)
    grime += step(0.62, 0.95, down) * 0.10 * body * (np.abs(N[:, 0]) > 0.5)
    grime += body * step(0.2, 0.8, -N[:, 1]) * step(0.0, 0.8, -0.9 - z) * (0.16 + 0.30 * step(0.5, 0.9, streak))
    # Bare, heat-browned skin round the engines, just ahead of the nozzles.
    c = j.at(j.d["nozzles"][0])
    near = step(1.15, 0.85, np.hypot(np.abs(x) - c[0], y - c[1]))
    hot = body * near * step(c[2] + 2.4, c[2] + 2.2, z)
    col[:] = mix(col, lin((96, 91, 84)), hot * 0.60)
    metal[:] = np.maximum(metal, hot * 0.45)
    grime += body * near * step(c[2] + 3.6, c[2] + 2.2, z) * 0.20 * (0.6 + 0.8 * n4)
    rub = sum(ak.value_noise(P @ TURN * f, 21 + i).astype(np.float32) * w for i, (f, w) in enumerate(((7.0, 0.45), (17.0, 0.33), (41.0, 0.22))))
    walk = tx.any("wing", "fus") & (np.abs(x) < 2.0) & (np.abs(x) > 0.6) & (N[:, 1] > 0.6) & (z < 1.8) & (z > -3.0)
    tone += walk * step(0.50, 0.72, rub) * 0.11 - walk * 0.04
    rough += walk * 0.10
    tone *= 1 - np.clip(grime, 0, 0.6) * skin
    lead = tx.any("wing", "stab", "fin") & (N[:, 2] > 0.55)
    chip = lead * step(0.70, 0.80, ak.value_noise(P * 70.0, 31).astype(np.float32))
    col[:] = mix(col, lin((168, 170, 170)), chip * 0.6)
    col *= tone[:, None]
    rough[:] = np.clip(rough + skin * (grime * 0.35 + (n4 - 0.5) * 0.10 + (n30 - 0.5) * 0.06), 0.06, 1)
    return skin


def paint(j, uniq, scale, size, preview, log, font, look=None):
    """`look` is the module that has the colours, panels and markings."""
    import f16c_external as fx

    look = look or sys.modules[__name__]
    m = j.m
    j.font = font
    j.radome = j.at((0, 0, look.RADOME[j.name]))[2]
    tx, own, w, px, mask, names, (p, n, uv, edge) = fp.sample(uniq, scale, size)
    log(f"{len(own)} texels painted at {scale * size:.0f} per metre")
    col, rough, metal, wear = fp.base_colours(tx, names)
    H = np.zeros(len(own), np.float32)
    noise = tuple(ak.value_noise(tx.p * f, s).astype(np.float32) for f, s in ((1.4, 1), (5.0, 2), (38.0, 3)))
    look.camouflage(j, tx, col, rough)
    line, rivet = fp.panel_lines(tx, look.panels(j), px)
    fp.edge_lines(line, p, edge, own, w, px)
    s = np.nonzero(tx.any("fus"))[0]
    line[s] = np.maximum(line[s], np.clip((0.004 + px[s] * 0.5 - np.abs(tx.p[s, 2] - j.radome)) / px[s], 0, 1))
    H += rivet * 0.0005 - line * 0.0016
    skin = getattr(look, "weather", weather)(j, tx, col, rough, metal, noise)
    hard = ~skin & (wear > 0.15)
    col *= (1 - hard * wear * step(0.52, 0.85, ak.value_noise(tx.p * 17.0, 41).astype(np.float32)) * 0.45)[:, None]
    hardware(j, tx, col, rough, metal, H, px, noise[1], noise[2])
    if hasattr(look, "post_hardware"):
        look.post_hardware(j, tx, col, rough, metal, H, line, rivet, px, noise)
    fp.cockpit(m, tx, col, rough)
    for d in look.markings(j, scale * size):
        d.apply(tx, col, rough)
    seam = skin * line
    col *= (1 - 0.62 * seam)[:, None]
    col *= (1 - 0.22 * rivet * skin)[:, None]
    rough = np.clip(rough + 0.2 * seam, 0.06, 1)
    log("colour painted")
    others = [fx.rest_points(m, q) for q in m.pieces if q.source is not None]
    return fp.finish(
        m,
        tx,
        uniq,
        others,
        own,
        p,
        uv,
        n,
        skin,
        mask,
        px,
        col,
        rough,
        metal,
        H,
        size,
        preview,
        log,
        look.least_light(tx),
        getattr(look, "SHARP", False),
        getattr(look, "SHARP_ORM", False),
        getattr(look, "AO_SAMPLES", 96),
    )
