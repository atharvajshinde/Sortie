"""Texture painting for the Tejas Mk 1 (`tejas_external.py`).

Works like `twin_jets_paint.py`, which does everything that is not listed here.
Colours were judged by eye against photographs of LA-5018, LA-5020 and LA-5022;
no paint code was found. Panel lines follow the usual places of frames and
doors, but are not a survey of the real aircraft. The serial is invented.
"""

from __future__ import annotations

import numpy as np
from PIL import Image, ImageDraw

import airframe_kit as ak
import twin_jets_paint as tp
from f16c_paint import Lettering, lin, mix, rect, step

SCHEME = {"tejas": dict(light=(143, 151, 153), dark=(134, 143, 145), radome=(206, 208, 206))}
RADOME = {"tejas": 4.62}
SCRIPT = "tejas_external.py"
SHARP = True
INK = (44, 48, 50)
SAFFRON, WHITE, GREEN = (214, 112, 48), (222, 222, 216), (30, 112, 62)


def roundel(size):
    """Saffron outside, white, green in the middle."""
    k = int(900 * size)
    im = Image.new("RGBA", (k, k), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    for r, c in ((1.0, SAFFRON), (0.68, WHITE), (0.34, GREEN)):
        q = k / 2 * r
        d.ellipse((k / 2 - q, k / 2 - q, k / 2 + q, k / 2 + q), fill=(*c, 255))
    return im


def flash(w, h, front_left):
    """Fin flash: saffron towards the nose."""
    im = Image.new("RGBA", (int(900 * w), int(900 * h)))
    d = ImageDraw.Draw(im)
    bands = (SAFFRON, WHITE, GREEN) if front_left else (GREEN, WHITE, SAFFRON)
    for i, c in enumerate(bands):
        d.rectangle((im.width * i / 3, 0, im.width * (i + 1) / 3, im.height), fill=(*c, 255))
    return im


def markings(j, tpm):
    t = Lettering(j.font, tpm)
    L, R, UP, DN = (0, 1), (0, -1), (1, 1), (1, -1)
    g = j.at
    yellow, red, pale = (206, 172, 44), (168, 44, 38), (70, 76, 78)
    for face, sx in ((L, 1), (R, -1)):
        t.text("LA-5100", g((0, 3.36, -5.02)), 0.13, face, ("fin",), INK)
        t.image(flash(0.40, 0.27, sx > 0), g((0, 2.98, -5.02)), 900, face, ("fin",))
        t.image(roundel(0.30), g((0, 1.82, 3.02)), 900, face, ("fus",))
        t.text("TEJAS", g((0, 1.86, 3.78)), 0.10, face, ("fus",), INK)
        t.text("RESCUE", g((0, 1.56, 3.08)), 0.050, face, ("fus",), yellow)
        arrow = Image.new("RGBA", (300, 90), (0, 0, 0, 0))
        ImageDraw.Draw(arrow).polygon([(0, 45), (80, 4), (80, 28), (298, 28), (298, 62), (80, 62), (80, 86)], fill=(*yellow, 255))
        t.image(arrow if sx > 0 else arrow.transpose(Image.FLIP_LEFT_RIGHT), g((0, 1.48, 3.08)), 1100, face, ("fus",))
        tri = Image.new("RGBA", (190, 170), (0, 0, 0, 0))
        d = ImageDraw.Draw(tri)
        d.polygon([(2, 2), (188, 2), (95, 168)], fill=(*red, 255))
        d.polygon([(42, 24), (148, 24), (95, 118)], fill=(226, 226, 222, 255))
        t.image(tri, g((0, 1.85, 2.66)), 1000, face, ("fus",))
        t.text("DANGER\nJET INTAKE", g((0, 1.50, 0.86)), 0.042, face, ("nac",), red, box=yellow)
        t.text("NO STEP", g((sx * 2.3, 0, -3.62)), 0.060, UP, ("wing",), INK)
        t.text("NO STEP", g((sx * 3.3, 0, -3.74)), 0.060, UP, ("wing",), INK)
        t.image(roundel(0.42), g((sx * 3.05, 0, -3.02)), 900, UP, ("wing",))
        t.image(roundel(0.42), g((sx * 3.05, 0, -3.02)), 900, DN, ("wing",))
        t.text("FUEL", g((0, 1.95, -0.60)), 0.036, face, ("fus",), pale)
    return t.out


def least_light(tx):
    """The wing skins run a little way under the body's, which would bake into
    scribbles along the roots."""
    return (0.94 * tx.any("wing")).astype(np.float32)


def panels(j):
    cy, cz = j.cg[1], j.cg[2]
    Z = lambda v: v - cz  # noqa: E731
    Y = lambda v: v - cy  # noqa: E731
    frames = [4.05, 3.45, 2.85, 2.2, 1.55, 0.9, 0.25, -0.45, -1.15, -1.85, -2.55, -3.25, -3.95, -4.6, -5.2]
    stringers = (1.40, 1.72, 2.06)
    ends = frames[0], frames[-1]
    side = [((Z(z), Y(0.8)), (Z(z), Y(2.7))) for z in frames] + [((Z(ends[0]), Y(y)), (Z(ends[1]), Y(y))) for y in stringers]
    boxes, lids = [], []
    for i, (a, b) in enumerate(zip(frames[1:-1], frames[2:])):
        y = stringers[i % 3] + 0.05
        boxes += rect(Z(a - 0.12), Z(b + 0.17), Y(y), Y(y + 0.13 + 0.03 * (i % 2)))
        x = (0.10, 0.22, 0.34)[i % 3]
        for s in (1, -1):
            lids += rect(s * x, s * (x + 0.17), Z(a - 0.15), Z(b + 0.14))
    across = [((-0.9, Z(z)), (0.9, Z(z))) for z in frames]
    along = [((s * x, Z(1.5)), (s * x, Z(ends[1]))) for x in (0.20, 0.46) for s in (1, -1)]
    wing, wing_box = [], []
    for s in (1, -1):
        for a, b in (((0.6, -0.10), (3.6, -3.42)), ((0.6, -1.55), (3.7, -3.62)), ((0.6, -2.85), (3.8, -3.74)), ((0.6, -3.72), (3.9, -3.78))):
            wing.append(((s * a[0], Z(a[1])), (s * b[0], Z(b[1]))))
        for x in (1.15, 1.72, 2.20, 2.75, 3.30):
            lead = 0.55 - max(x - 1.6, 0) * 1.74
            wing.append(((s * x, Z(lead)), (s * x, Z(-3.8))))
        for x, z in ((1.42, -1.10), (1.42, -2.60), (1.96, -1.95), (2.46, -2.75), (2.0, -3.3)):
            wing_box += rect(s * (x - 0.14), s * (x + 0.14), Z(z + 0.11), Z(z - 0.11))
    fin = [((Z(-3.9), Y(2.5)), (Z(-5.55), Y(4.0))), ((Z(-4.7), Y(2.5)), (Z(-5.65), Y(4.0)))] + [((Z(-3.4), Y(y)), (Z(-5.6), Y(y))) for y in (2.75, 3.2, 3.65, 3.93)]
    body = ("fus", "nac")
    return [
        ("side", body, side, 0.0018, True), ("side", body, boxes, 0.0022, True),
        ("top", body, across + along, 0.0018, True), ("bottom", body, across + along, 0.0018, True),
        ("top", body, lids, 0.0022, True), ("bottom", body, lids, 0.0022, True),
        ("both", ("wing",), wing, 0.0018, True), ("both", ("wing",), wing_box, 0.0020, True), ("side", ("fin",), fin, 0.0018, True),
    ]


def camouflage(j, tx, col, rough):
    s, (x, y, z) = SCHEME[j.name], tx.p.T
    light, dark = (np.tile(lin(s[k]), (len(x), 1)) for k in ("light", "dark"))
    skin = tx.any("fus", "nac", "wing", "fin", "rail", "tankfin", "antenna")
    # One grey; skins of different materials take it a little differently.
    tone = ak.value_noise(np.stack([np.floor(z / 0.66), np.floor(np.abs(x) / 0.55), np.floor(y / 0.34)], 1) + 0.001, 91).astype(np.float32)
    col[skin] = mix(light, dark, tone)[skin]
    rough[skin] = 0.44
    # Radio-clear plastics: the radome, and the cap of the fin.
    nose = tx.any("fus") & (z > j.radome)
    col[nose], rough[nose] = lin(s["radome"]), 0.40
    g = j.cg
    # Pale green formation lights.
    glow = (tx.any("fus") & (np.abs(z - (3.98 - g[2])) < 0.17) & (np.abs(y - (1.62 - g[1])) < 0.022) & (np.abs(tx.n[:, 0]) > 0.4)) | (
        tx.any("fus") & (np.abs(z - (-4.35 - g[2])) < 0.17) & (np.abs(y - (1.98 - g[1])) < 0.022) & (np.abs(tx.n[:, 0]) > 0.4))
    col[glow] = lin((188, 196, 160))
    # Red line beside which nobody may walk.
    line = tx.any("wing") & (tx.n[:, 1] > 0.5) & (np.abs(np.abs(x) - 1.02) < 0.006) & (z < 0.6 - g[2]) & (z > -3.7 - g[2])
    col[line] = lin((150, 52, 46))


def weather(j, tx, col, rough, metal, noise):
    """Cleaner than the older jets: half their dirt."""
    c, r = col.copy(), rough.copy()
    skin = tp.weather(j, tx, col, rough, metal, noise)
    col[:] = mix(c, col, np.where(skin, 0.55, 1.0).astype(np.float32))
    rough[:] = r + (rough - r) * np.where(skin, 0.6, 1.0)
    return skin


def paint(j, uniq, scale, size, preview, log, font):
    import tejas_paint as here

    return tp.paint(j, uniq, scale, size, preview, log, font, here)
