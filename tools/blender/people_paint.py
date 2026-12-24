"""Painted textures of `people.py`: cloth, skin, hair and equipment. All original, made from rules and noise;
there are no photographs. Colours are 8-bit sRGB here and are mixed as such."""

from __future__ import annotations

import numpy as np

import people_body as pb
import people_gear as pg
import people_kit as pk
from people_body import along, arm_part
from people_kit import V, smooth

N1, N2, N3 = pk.Noise(11), pk.Noise(23), pk.Noise(37)


class Texels:
    """Everything known about the texels of one part. `m` is the size of a texel in metres."""

    def __init__(self, p, n, c, w, ridge, extra, m, look: pb.Look):
        self.p, self.n, self.c, self.w = p, n, c, w
        self.ridge, self.extra, self.m, self.look = ridge, extra, m, look


def rgb(*v):
    return np.array(v, np.float32)


def mix(a, b, t):
    t = np.asarray(t, np.float32)
    return a + (b - a) * (t[..., None] if t.ndim else t)


def line(d, half, m):
    """Coverage of a line `half` wide at distance `d`, at least a texel soft. Metres."""
    return smooth(half + 0.7 * m, max(half - 0.5 * m, 0.0), np.abs(d))


CAMO = (rgb(142, 132, 104), rgb(98, 106, 76), rgb(74, 66, 50), rgb(168, 158, 130))


def camouflage(c):
    """Blotches in four muted colours. They lie in space, so that they cross seams without a break."""
    q = c * V(1.0, 0.72, 1.0)
    bend = np.stack([N1(q, 1.7), N2(q, 1.7), N3(q, 1.7)], -1) * 0.35
    q = q + bend
    a, b, d = N1.layers(q + 3.1, 1.05, 3), N2.layers(q + 9.7, 1.35, 3), N3.layers(q + 5.3, 2.3, 3)
    col = np.broadcast_to(CAMO[0], (*a.shape, 3)).astype(np.float32)
    s = 0.05
    col = mix(col, CAMO[1], smooth(-s, s, a - 0.02))
    col = mix(col, CAMO[2], smooth(-s, s, b - 0.17))
    return mix(col, CAMO[3], smooth(-s, s, d - 0.27))


def cloth(t: Texels, base, seams=True):
    """Weave, wear on the ridges of folds, dirt where work leaves it, and sewn seams."""
    c, w = t.c, t.w
    col = np.broadcast_to(base, c.shape).astype(np.float32).copy()
    fine = N1(t.p, 310.0) * 0.5 + N2(t.p, 130.0) * 0.5
    col *= (1 + 0.05 * fine + 0.06 * N3.layers(c, 1.3, 4))[:, None]
    worn = smooth(0.001, 0.006, t.ridge)
    col = mix(col, col * 1.10 + 7, 0.6 * worn)
    col *= (1 - 0.16 * smooth(-0.001, -0.007, t.ridge))[:, None]
    leg = w[:, [pk.JOINT[n + s] for n in ("Thigh", "Shin", "Foot") for s in "LR"]].sum(1)
    knee = np.exp(-(((c[:, 1] + 3.6) / 0.7) ** 2)) * smooth(0.2, 0.8, c[:, 2]) * leg
    low = smooth(-6.0, -7.2, c[:, 1]) * leg
    cuff = smooth(0.70, 0.92, pb.forearm(c, w))
    dirt = np.clip(0.55 * knee + 0.5 * low + 0.45 * cuff + 0.10, 0, 1) * smooth(-0.25, 0.5, N2.layers(c, 2.1, 4))
    col = mix(col, rgb(74, 66, 54), 0.42 * dirt)
    h = np.zeros(len(c))
    if seams:
        sew = np.zeros(len(c))
        d = np.abs(pg.two_sides(c)) * 0.1
        sew = np.maximum(sew, line(d, 0.0012, t.m))
        arm = arm_part(w)
        sew = np.maximum(sew, line((arm - 0.5) * 0.06, 0.0012, t.m))
        placket = np.where((c[:, 2] > 0.4) & (c[:, 1] > 0.0) & (arm < 0.3), c[:, 0] * 0.1, 1.0)
        sew = np.maximum(sew, line(placket - 0.017, 0.0010, t.m))
        sew = np.maximum(sew, 0.8 * line(placket + 0.004, 0.0012, t.m))
        yoke = np.where((c[:, 1] > 2.0) & (arm < 0.45), (c[:, 1] - 4.72) * 0.1, 1.0)
        sew = np.maximum(sew, 0.8 * line(yoke, 0.0010, t.m))
        knees = np.where(leg > 0.5, np.abs(np.abs(c[:, 1] + 3.55) - 1.0) * 0.1 + 0.2 * (c[:, 2] < 0.25), 1.0)
        sew = np.maximum(sew, 0.7 * line(knees, 0.0010, t.m))
        col *= (1 - 0.38 * sew)[:, None]
        h -= 0.0012 * sew
    return col, np.full(len(c), 0.93), h + 0.00018 * fine


def paint(mat: str, t: Texels):
    """Colour, roughness, height (metres) and glow of the texels of one part."""
    c = t.c
    glow = np.zeros(len(c))
    if mat in ("coverall", "suitbelt"):
        col, rough, h = cloth(t, rgb(98, 104, 80) * (0.86 if mat == "suitbelt" else 1.0), mat == "coverall")
    elif mat == "camo":
        col, rough, h = cloth(t, camouflage(c))
    elif mat == "cap":
        col, rough, h = cloth(t, camouflage(c * 1.15 + 4), False)
        col *= (1 - 0.3 * line((c[:, 1] - 8.06) * 0.1, 0.0009, t.m))[:, None]
    elif mat == "cap olive":
        col, rough, h = cloth(t, rgb(92, 97, 74), False)
        col *= (1 - 0.3 * line((c[:, 1] - 8.06) * 0.1, 0.0009, t.m))[:, None]
    elif mat == "helmet":
        col, rough, h = cloth(t, camouflage(c * 1.1 + 11), False)
        col = mix(col, rgb(52, 48, 38), 0.8 * line(np.abs(np.abs(c[:, 0]) - 0.46) * 0.1, 0.0012, t.m))
    elif mat == "vest":
        col, rough, h = vest(t)
    elif mat == "carrier":
        col, rough, h = cloth(t, rgb(112, 103, 78), False)
        rows = np.abs(((t.p[:, 1] / 0.038) % 1.0) - 0.5) * 0.038
        web = smooth(0.0125, 0.0115, rows)
        col *= (0.90 + 0.14 * web - 0.25 * line(rows - 0.012, 0.0008, t.m))[:, None]
        h = h + 0.0011 * web
    elif mat in ("skin", "arm", "hand"):
        col, rough, h = skin(t, mat)
    elif mat == "eye":
        return (*eye(t), glow)
    elif mat == "hair":
        col, rough, h = hair(t)
    elif mat == "mouth":
        col, rough, h = np.broadcast_to(rgb(46, 22, 20), c.shape).copy(), np.full(len(c), 0.6), np.zeros(len(c))
    elif mat == "glove":
        col = np.broadcast_to(rgb(86, 82, 66), c.shape).copy()
        f = pb.forearm(c, t.w)
        inside = smooth(-0.1, 0.35, (t.n * palm_side(t)).sum(1))
        col = mix(col, rgb(120, 92, 62), inside * smooth(1.05, 1.15, f))
        col = mix(col, rgb(60, 58, 48), smooth(1.02, 1.0, f) * smooth(0.96, 0.98, f))
        col *= (1 + 0.06 * N1(t.p, 260.0) + 0.14 * N2.layers(c, 4.0, 4))[:, None]
        rough, h = np.full(len(c), 0.85) - 0.12 * inside, 0.0002 * N1(t.p, 260.0)
    elif mat == "boot":
        col = np.broadcast_to(rgb(118, 96, 70), c.shape) * (1 + 0.12 * N2.layers(c, 3.0, 4))[:, None]
        tongue = smooth(0.23, 0.19, np.abs(c[:, 0])) * smooth(0.95, 1.15, c[:, 1]) * (c[:, 2] > 0)
        col = mix(col, rgb(96, 80, 58), tongue)
        sew = np.maximum(line((np.abs(c[:, 0]) - 0.25) * 0.1, 0.0009, t.m) * (c[:, 2] > 0) * (c[:, 1] > 0.8),
                         line((c[:, 2] - 1.12 - 0.25 * c[:, 1]) * 0.1, 0.0009, t.m) * (c[:, 1] < 0.85))
        sew = np.maximum(sew, line((c[:, 2] + 0.12 + 0.25 * c[:, 1]) * 0.1, 0.0009, t.m) * (c[:, 1] < 1.1))
        col *= (1 - 0.35 * sew)[:, None]
        col = mix(col, rgb(84, 76, 64), 0.6 * smooth(0.7, 0.1, c[:, 1]) * smooth(-0.3, 0.4, N3.layers(c, 2.6, 4)))
        rough, h = np.full(len(c), 0.80), -0.001 * sew + 0.0002 * N1(t.p, 420.0)
    else:
        flat = {
            "sole": (rgb(44, 40, 35), 0.85), "lace": (rgb(74, 62, 46), 0.9), "black": (rgb(36, 36, 37), 0.55), "headset": (rgb(74, 80, 60), 0.5),
            "defender": (rgb(196, 146, 22), 0.42), "defender dark": (rgb(60, 66, 52), 0.5), "cranial": (rgb(150, 142, 120), 0.45), "strap": (rgb(106, 98, 74), 0.9),
            "leather": (rgb(112, 72, 42), 0.62), "handle": (rgb(168, 46, 26), 0.4), "lens": (rgb(52, 58, 58), 0.10), "rag": (rgb(140, 60, 48), 0.95),
            "rifle": (rgb(46, 46, 46), 0.48), "wand": (rgb(255, 104, 26), 0.4)}[mat]
        col = np.broadcast_to(flat[0], c.shape) * (1 + 0.09 * N2.layers(c, 5.0, 4))[:, None]
        rough, h = np.full(len(c), flat[1]) + 0.06 * N3.layers(c, 6.0, 3), np.zeros(len(c))
        if mat in ("defender", "headset", "defender dark"):
            pad = smooth(1.06, 1.02, np.abs(c[:, 0])) * (c[:, 1] < 7.75)
            col = mix(col, rgb(34, 34, 34), pad)
        elif mat == "cranial":
            tape = np.maximum(line((np.abs(c[:, 0]) - 0.02) * 0.1, 0.011, t.m) * (c[:, 2] < 0.6), 0)
            col = mix(col, rgb(196, 198, 194), tape)
            rough = rough - 0.15 * tape
        elif mat == "handle":
            col = np.where(c[:, :1] < -0.25, col, np.where(c[:, :1] < 0.05, col * V(0.35, 0.35, 0.4), np.where(c[:, :1] < 0.30, col * V(1.1, 3.2, 0.6), col * V(0.35, 1.3, 4.0))))
            col = np.where(c[:, 1:2] < 5.02, rgb(140, 142, 144), col)
        elif mat == "wand":
            grip = smooth(0.80, 0.76, c[:, 1])
            col = mix(col, rgb(34, 34, 35), grip)
            col = mix(col, rgb(255, 150, 60), smooth(0.9, 1.6, c[:, 1]) * 0.35)
            glow = 1 - grip
        elif mat == "sole":
            lug = smooth(0.10, 0.02, np.abs(((c[:, 2] / 0.16) % 1.0) - 0.5)) * smooth(-0.05, -0.12, c[:, 1])
            col *= (1 - 0.4 * lug)[:, None]
        elif mat == "rifle":
            hot = smooth(0.0002, 0.0012, t.ridge)
            col = mix(col, rgb(96, 94, 90), 0.5 * hot)
            tan = ((c[:, 2] < -1.6) | ((c[:, 2] > 1.0) & (c[:, 2] < 3.0)) | ((c[:, 1] < -0.35) & (c[:, 2] < 0)))
            col = np.where(tan[:, None], col * rgb(2.15, 1.95, 1.50), col)
    return np.clip(col, 6, 238), np.clip(rough, 0.08, 1.0), h, glow


def palm_side(t: Texels):
    return np.broadcast_to(pk.unit(V(-0.55, -0.62, -0.55)), t.n.shape)


def vest(t: Texels):
    """Fluorescent yellow with silver bands, each edged in orange."""
    c = t.c
    col, rough, h = cloth(t, rgb(196, 214, 44), False)
    a = np.minimum(np.abs(c[:, 1] - 1.25), np.abs(c[:, 1] - 2.75))
    up = np.where(c[:, 1] > 2.75, np.abs(np.abs(c[:, 0]) - 0.92), 9.0)
    d = np.minimum(a, up)
    soft = max(0.008, 7.0 * t.m)
    band, edge = smooth(0.255 + soft, 0.255 - soft, d), smooth(0.395 + soft, 0.395 - soft, d)
    col = mix(col, rgb(226, 96, 30), edge)
    glass = 1 + 0.05 * N1(t.p, 500.0)
    col = mix(col, rgb(188, 191, 190) * glass[:, None], band)
    zip_ = np.where(c[:, 2] > 0.4, np.abs(c[:, 0]) * 0.1, 1.0)
    col = mix(col, rgb(40, 42, 40), line(zip_, 0.0035, t.m))
    hem = pg.vest_shape(c, t.w)
    col = mix(col, rgb(48, 52, 46), smooth(0.008 + 0.5 * t.m, 0.008 - 0.5 * t.m, hem))
    return col, rough - 0.45 * band, h + 0.0006 * edge


def hair(t: Texels):
    c = t.c
    a = np.arctan2(c[:, 0], c[:, 2] - 0.25)
    q = np.stack([a * 1.3, c[:, 1] * 0.16, c[:, 2] * 0.10], 1)
    strand = 0.6 * N1(q, 15.0) + 0.4 * N2(q, 37.0)
    base = rgb(*t.look.hair)
    col = np.broadcast_to(base, c.shape) * (1 + 0.42 * strand + 0.12 * N3.layers(c, 1.4, 3))[:, None]
    if t.look.age > 0.5:
        # Greyer at the temples.
        col = mix(col, rgb(168, 164, 158), 0.45 * smooth(0.1, 0.5, strand + 0.4 * smooth(7.8, 7.2, c[:, 1])))
    return col, np.full(len(c), 0.62) - 0.1 * strand, 0.0007 * strand


BROW = np.array([(0.125, 7.465), (0.20, 7.495), (0.30, 7.520), (0.40, 7.518), (0.50, 7.482), (0.58, 7.425)])


def skin(t: Texels, mat):
    c, look = t.c, t.look
    base = rgb(*look.skin)
    dark = float(smooth(190, 90, base.mean()))
    blood = mix(rgb(196, 96, 84), rgb(110, 54, 44), dark)
    col = np.broadcast_to(base, c.shape).astype(np.float32).copy()
    col *= (1 + 0.035 * N1.layers(c, 2.4, 4) + 0.02 * N2(c, 34.0))[:, None]
    col = mix(col, blood, 0.05 + 0.05 * N3.layers(c, 4.5, 3))
    pores = N1(c, 46.0) * 0.5 + N2(c, 90.0) * 0.5
    rough = np.full(len(c), 0.56)
    h = 0.00006 * pores
    if mat != "skin":
        # Knuckles and finger tips are redder, veins and tendons are in the mesh.
        f = pb.forearm(c, t.w)
        col = mix(col, blood, 0.22 * smooth(1.25, 1.6, f) * smooth(-0.2, 0.5, N2.layers(c, 5.0, 3)))
        if mat == "arm":
            col = mix(col, base * 0.80, 0.25 * smooth(0.2, 0.9, f))
        return np.clip(col, 0, 235), rough, h
    x, y, z = np.abs(c[:, 0]), c[:, 1], c[:, 2]
    ball = lambda a, b, d, r: np.exp(-(((x - a) ** 2 + (y - b) ** 2 + (z - d) ** 2) / r**2))  # noqa: E731
    front = smooth(0.4, 0.9, z)
    # Blood under the skin: cheeks, nose, ears, chin. Bone near the surface is paler.
    col = mix(col, blood, np.clip(0.26 * ball(0.50, 6.95, 1.25, 0.27) + 0.30 * ball(0, 6.98, 1.75, 0.16) + 0.10 * ball(0, 6.28, 1.45, 0.22), 0, 1) * (1 - 0.45 * dark))
    ears = smooth(0.78, 0.86, x) * (y > 6.8) * (y < 7.6) * (z < 0.6)
    col = mix(col, blood, 0.24 * ears)
    col = mix(col, base * 1.08 + 5, 0.35 * ball(0, 7.8, 1.4, 0.35))
    socket = ball(0.31, 7.24, 1.40, 0.155)
    col = mix(col, base * V(0.70, 0.62, 0.64), (0.42 + 0.25 * look.age) * socket)
    col = mix(col, base * V(0.74, 0.66, 0.66), 0.35 * ball(0.135, 7.27, 1.45, 0.075))
    # Folds from the nose to the mouth.
    fold = np.exp(-(((x - np.interp(y, [6.55, 6.95], [0.335, 0.205])) / 0.025) ** 2)) * smooth(6.52, 6.62, y) * smooth(6.98, 6.90, y) * front
    col = mix(col, base * V(0.72, 0.64, 0.62), (0.12 + 0.30 * look.age) * fold)
    if look.age > 0.5:
        for k in range(3):
            d = y - (7.74 + 0.10 * k + 0.02 * N1(c * V(1, 0, 0), 4.0))
            col *= (1 - 0.14 * np.exp(-((d / 0.011) ** 2)) * smooth(0.55, 0.3, x) * front)[:, None]
    if look.name == "Loader":
        spots = smooth(0.46, 0.60, N2(c, 21.0)) * (ball(0.42, 7.02, 1.35, 0.32) + ball(0, 7.05, 1.65, 0.24))
        col = mix(col, rgb(168, 104, 74), 0.50 * np.clip(spots, 0, 1))
    # Lips, from where the mouth shapes move the base mesh.
    lips = smooth(0.30, 0.62, t.extra)
    colour = mix(mix(base, rgb(184, 84, 82), 0.52 if look.woman else 0.36), base * V(0.70, 0.55, 0.55), 0.8 * dark)
    col = mix(col, colour, 0.85 * lips)
    parting = np.exp(-(((y - 6.655) / 0.012) ** 2)) * smooth(0.27, 0.22, x) * smooth(1.2, 1.4, z)
    col = mix(col, base * V(0.34, 0.20, 0.20), 0.60 * parting)
    rough = rough - 0.16 * lips - 0.06 * ball(0, 7.0, 1.7, 0.25) - 0.05 * ball(0, 7.8, 1.4, 0.4)
    # Beard shadow.
    if look.stubble:
        jaw = smooth(0, 0.14, np.interp(z, [0.4, 0.62, 1.0, 1.35], [7.1, 6.98, 6.66, 6.58]) - y) * smooth(5.95, 6.12, y) * smooth(0.25, 0.5, z)
        lip = smooth(0.32, 0.24, x) * smooth(6.69, 6.72, y) * smooth(6.88, 6.82, y) * front
        hairs = 0.62 + 0.38 * smooth(-0.1, 0.35, N1(c, 60.0) + 0.5 * N2(c, 31.0))
        tint = rgb(*look.hair) * 0.55 + base * 0.32
        col = mix(col, tint, 0.62 * look.stubble * np.maximum(jaw, lip) * (1 - lips) * hairs)
    # Hair roots, where a cap leaves the shaved sides visible.
    root = smooth(-0.009, 0.005, pg.hairline(c, look.woman) + 0.006 * N1(c * V(1.0, 0.25, 1.0), 38.0) + 0.003 * N2(c, 12.0))
    col = mix(col, rgb(*look.hair) * (0.9 + 0.3 * N1(c * V(1, 0.3, 1), 30.0))[:, None], 0.9 * root)
    # Eyebrows: short hairs along an arch.
    seg, best, at = BROW[1:] - BROW[:-1], np.full(len(c), 9.0), np.zeros(len(c))
    for k, (a, d) in enumerate(zip(BROW[:-1], seg)):
        s = np.clip(((x - a[0]) * d[0] + (y - a[1]) * d[1]) / (d @ d), 0, 1)
        r = np.hypot(x - a[0] - s * d[0], y - a[1] - s * d[1])
        at, best = np.where(r < best, (k + s) / len(seg), at), np.minimum(r, best)
    wide = np.interp(at, [0, 0.12, 0.35, 0.7, 1], [0.020, 0.036, 0.038, 0.027, 0.006]) * (0.74 if look.woman else 1.05)
    # Hairs lean outwards along the arch. They thin the edge and never break the arch up; what is finer than a
    # texel is left out.
    lean = np.stack([(x - 0.9 * y) * 1.0, 0.18 * (y + 0.9 * x), np.where(c[:, 0] > 0, 0.0, 5.0)], 1)
    hairs = N1(lean, 55.0) * float(smooth(0.0022, 0.0008, t.m))
    soft = 0.35 + 0.5 * t.m * 10 / 0.03
    brow = smooth(1.0 + soft, 1.0 - soft, best / wide + 0.22 * hairs) * front
    col = mix(col, rgb(*look.hair) * (0.75 if look.age < 0.5 else 0.9), (0.80 - 0.2 * look.age + 0.10 * hairs) * brow)
    # Lash line and the fold over it.
    lash = LASHES
    near = np.nonzero((np.abs(x - 0.33) < 0.32) & (np.abs(y - 7.28) < 0.22) & (z > 0.9))[0]
    for pts, reach, k in ((lash[0], 0.026, 0.90), (lash[1], 0.016, 0.45)):
        q = np.stack([x[near], y[near], z[near]], 1)
        d = np.full(len(q), 9.0)
        for p in pts:
            d = np.minimum(d, np.linalg.norm(q - p, axis=1))
        a = k * smooth(reach * (1.2 if look.woman else 0.95), reach * 0.45, d)
        col[near] = mix(col[near], rgb(30, 21, 19), a)
    return np.clip(col, 0, 235), rough, h


LASHES: list = []


def prepare(base: pk.Base):
    """Finds the lash lines and the lips on the base mesh."""
    LASHES.clear()
    for g in ("helper-l-eyelashes-2", "helper-l-eyelashes-1"):
        ids = sorted({i for f in base.faces[g] for i, _ in f})
        q = base.v[ids]
        # Lashes start at the eyeball and leave it forwards.
        d = np.linalg.norm(q - V(0.31, 7.285, 1.245), axis=1)
        q = q[d < np.percentile(d, 55)]
        fine = [q]
        for i in range(len(q)):
            j = np.argsort(np.linalg.norm(q - q[i], axis=1))[1:3]
            fine += [q[i] + (q[j] - q[i]) * s for s in (0.33, 0.66)]
        LASHES.append(np.concatenate(fine))
    lips = np.zeros(len(base.v))
    for n in ("mouth/mouth-upperlip-volume-incr", "mouth/mouth-lowerlip-volume-incr"):
        d = np.linalg.norm(base.target(n), axis=1)
        lips = np.maximum(lips, d / np.percentile(d[d > 0], 85))
    return np.clip(lips[:13380], 0, 1)


def eye(t: Texels):
    c = t.c
    x = np.abs(c[:, 0]) - 0.31
    r = np.hypot(x, c[:, 1] - 7.285)
    col = np.broadcast_to(rgb(206, 199, 192), c.shape).astype(np.float32).copy()
    col = mix(col, rgb(186, 128, 118), 0.45 * smooth(0.075, 0.14, np.abs(x)))
    a = np.arctan2(c[:, 1] - 7.285, x)
    ray = N1(np.stack([np.cos(a), np.sin(a), r * 3], 1), 9.0)
    iris = rgb(*t.look.iris) * (1 + 0.35 * ray)[:, None]
    iris = mix(iris, rgb(*t.look.iris) * 1.5 + 8, 0.5 * smooth(0.045, 0.025, r))
    iris = mix(iris, rgb(18, 14, 12), smooth(0.050, 0.061, r) * 0.85)
    col = mix(col, iris, smooth(0.0655, 0.0595, r))
    col = mix(col, rgb(9, 8, 8), smooth(0.027, 0.022, r))
    # The upper lid shades the ball.
    col *= (1 - 0.50 * smooth(7.315, 7.375, c[:, 1]))[:, None]
    return np.clip(col, 5, 225), np.full(len(c), 0.10), np.zeros(len(c))
