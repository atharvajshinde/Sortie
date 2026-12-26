"""Painted textures of `escape.py`: flight suit, G-suit, webbing, helmet, visor, mask and the seat. All original and
made from rules and noise. Colours are 8-bit sRGB, as in `people_paint.py`, whose skin is used for the face."""

from __future__ import annotations

import math

import numpy as np

import escape_gear as eg
import people_kit as pk
import people_paint as pp
from people_body import arm_part
from people_kit import V, smooth
from people_paint import N1, N2, N3, line, mix, rgb

base_paint = pp.paint


def weave(t, col, step=0.0016, deep=0.00020):
    """Twill, as far as a texel can hold it."""
    q = t.p
    fine = np.sin((q[:, 0] + q[:, 1] + q[:, 2]) * 2 * math.pi / max(step, 2.2 * t.m)) * N1(q, 90.0)
    return col * (1 + 0.035 * fine)[:, None], deep * fine


def stitched(t, d, col, h, half=0.0009):
    """Two rows of stitches beside a seam at distance `d` (metres)."""
    s = np.maximum(line(d - 0.0030, half, t.m), line(d + 0.0030, half, t.m))
    seam = line(d, 0.0008, t.m)
    return mix(col, col * 0.62, np.maximum(0.55 * s, 0.8 * seam)), h - 0.0009 * seam + 0.0003 * s


def fabric(t, base, dirt=0.35):
    c = t.c
    col = np.broadcast_to(base, c.shape).astype(np.float32) * (1 + 0.055 * N3.layers(c, 1.3, 4) + 0.03 * N2(t.p, 130.0))[:, None]
    worn = smooth(0.0006, 0.0045, t.ridge)
    col = mix(col, col * 1.16 + 6, 0.55 * worn)
    col = col * (1 - 0.20 * smooth(-0.0005, -0.006, t.ridge))[:, None]
    col = mix(col, rgb(72, 64, 50), dirt * smooth(0.0, 0.6, N2.layers(c, 2.1, 4)) * 0.5)
    col, h = weave(t, col)
    return col, np.full(len(c), 0.92), h


def disc(t, at, r, side=0):
    """Distance from the middle of a round badge over its radius; far away on the other side of the body."""
    d = np.linalg.norm(t.c - V(*at), axis=1) / r
    return np.where(side * t.c[:, 0] >= 0, d, 9.0)


def flight_suit(t):
    c, w = t.c, t.w
    col, rough, h = fabric(t, rgb(92, 99, 76))
    arm, up = arm_part(w), c[:, 1]
    leg = w[:, [pk.JOINT[n + s] for n in ("Thigh", "Shin", "Foot") for s in "LR"]].sum(1)
    front = c[:, 2] > 0.35
    col, h = stitched(t, np.abs(pp.pg.two_sides(c)) * 0.1, col, h)
    col, h = stitched(t, (arm - 0.5) * 0.06, col, h)
    yoke = np.where((up > 2.0) & (arm < 0.45), np.abs(up - 4.85) * 0.1, 1.0)
    col, h = stitched(t, yoke, col, h)
    # The long brass zip with its flap, slanted chest zips, and the ones on thighs and shins.
    zips = [np.where(front & (up > -0.5) & (arm < 0.3), np.abs(c[:, 0]), 9.0)]
    for s in (1, -1):
        x = s * c[:, 0]
        slant = np.abs((x - 0.55) * 0.80 + (up - 3.75) * 0.60)
        zips.append(np.where(front & (arm < 0.3) & (np.abs((x - 0.55) * -0.6 + (up - 3.75) * 0.8) < 0.72) & (x > 0), slant, 9.0))
    a = eg.around(c)
    zips.append(np.where((leg > 0.5) & (up > -7.2) & (up < -5.0), np.abs(a - 1.55) * 0.55, 9.0))
    zips.append(np.where((leg > 0.5) & (up > -3.1) & (up < -1.3), np.abs(a - 0.75) * 0.9, 9.0))
    d = 0.1 * np.min(zips, 0)
    col = mix(col, col * 0.80, smooth(0.012, 0.010, d))
    teeth = 0.75 + 0.25 * np.sign(np.sin(up * 2 * math.pi / 0.028)) * float(smooth(0.0020, 0.0008, t.m))
    zipped = smooth(0.0030 + 0.5 * t.m, 0.0030 - 0.5 * t.m, d)
    col = mix(col, rgb(126, 112, 74) * teeth[:, None], zipped)
    rough = rough - 0.42 * zipped
    h = h + 0.0010 * zipped - 0.0006 * line(d - 0.011, 0.0012, t.m)
    # Invented squadron badges on both sleeves.
    for s, field, mark in ((1, rgb(28, 44, 82), rgb(214, 176, 58)), (-1, rgb(112, 26, 24), rgb(222, 220, 208))):
        q = np.linalg.norm((c - V(s * 2.18, 4.80, 0.12)) * V(0.35, 0.75, 1.0), axis=1) / 0.40
        q = np.where((s * c[:, 0] > 1.4) & (arm > 0.4), q, 9.0)
        out = np.where(q < 1.0, 1.0, 0.0)
        wing = np.abs((c[:, 1] - 4.80) - 0.55 * np.abs(c[:, 2] - 0.12) + 0.08)
        col = mix(col, field, smooth(1.02, 0.96, q))
        col = mix(col, mark, smooth(0.055, 0.035, wing) * smooth(0.76, 0.70, q))
        col = mix(col, mark, smooth(0.80, 0.84, q) * smooth(1.0, 0.95, q))
        h = h + 0.0011 * out
    return col, rough, h


def g_suit(t):
    c, w = t.c, t.w
    col, rough, h = fabric(t, rgb(70, 78, 58), 0.25)
    a, up = eg.around(c), c[:, 1]
    leg = np.maximum(eg.leg_of(w, 1), eg.leg_of(w, -1)) > 0.5
    # Laces up the outside of each leg, the long zip inside, and the edges of the bladders.
    lace = np.where(leg, np.abs(a - 1.75), 9.0)
    zone = smooth(0.17, 0.15, lace)
    cross = np.minimum(np.abs(np.mod(up * 6 + (a - 1.75) * 9, 1.0) - 0.5), np.abs(np.mod(up * 6 - (a - 1.75) * 9, 1.0) - 0.5))
    col = mix(col, rgb(40, 45, 34), 0.75 * zone)
    cord = zone * smooth(0.13, 0.07, cross)
    col = mix(col, rgb(116, 118, 92), cord)
    h = h + 0.0014 * cord - 0.0008 * zone
    zipped = np.where(leg, smooth(0.030, 0.020, np.abs(np.abs(a) - 0.95) + 9 * (a > 0)), 0.0)
    col = mix(col, rgb(112, 104, 78), zipped)
    h = h + 0.0009 * zipped
    edge = np.abs(eg.g_suit(c, w))
    col, h = stitched(t, edge - 0.008, col, h)
    pillow = np.where(leg, np.abs(np.abs(a) - 0.55) * 0.8, np.abs(np.abs(c[:, 0]) - 0.9)) * 0.1
    col, h = stitched(t, pillow, col, h)
    return col, rough, h


def webbing(t):
    q = t.p
    col = np.broadcast_to(rgb(86, 88, 66), q.shape).astype(np.float32) * (1 + 0.07 * N2.layers(t.c, 3.0, 3))[:, None]
    rib = np.sin((q[:, 1] + 0.6 * q[:, 0] + 0.3 * q[:, 2]) * 2 * math.pi / max(0.0030, 2.4 * t.m))
    col *= (1 + 0.09 * rib)[:, None]
    col = mix(col, col * 1.25 + 8, 0.5 * smooth(0.0004, 0.0022, t.ridge))
    return col, np.full(len(q), 0.80), 0.00025 * rib


def helmet(t):
    c = t.c
    col = np.broadcast_to(rgb(150, 154, 156), c.shape).astype(np.float32) * (1 + 0.03 * N2.layers(c, 2.0, 4))[:, None]
    # Broad reflective tape in an invented pattern, the seam over the crown, scuffs.
    ax = np.abs(c[:, 0])
    tape = smooth(0.012, -0.012, np.abs(c[:, 0]) - 0.13) * smooth(7.9, 8.0, c[:, 1])
    ear = np.hypot(c[:, 1] - 7.25, c[:, 2] - 0.15)
    ring = smooth(0.030, 0.015, np.abs(ear - 0.52)) * (ax > 0.7)
    chevron = np.where((ax > 0.55) & (c[:, 2] < 0.1), smooth(0.075, 0.055, np.abs(c[:, 1] - 7.75 - 0.9 * (c[:, 2] + 0.4))), 0.0)
    col = mix(col, rgb(46, 60, 88), np.maximum(tape, chevron))
    col = mix(col, rgb(92, 96, 98), 0.8 * ring)
    scuff = smooth(0.42, 0.60, N1(c * V(1, 6, 1), 7.0)) * smooth(0.0, 0.4, N2(c, 1.6))
    col = mix(col, rgb(190, 192, 190), 0.35 * scuff)
    grime = smooth(6.9, 6.4, c[:, 1])
    col = mix(col, rgb(86, 82, 74), 0.35 * grime)
    return col, 0.34 + 0.22 * scuff + 0.10 * N3.layers(c, 4.0, 3) - 0.08 * np.maximum(tape, chevron), 0.0005 * np.maximum(tape, chevron) - 0.0008 * ring


def mask(t):
    c = t.c
    col = np.broadcast_to(rgb(54, 57, 55), c.shape).astype(np.float32) * (1 + 0.06 * N2.layers(c, 5.0, 3))[:, None]
    seal = smooth(1.34, 1.24, c[:, 2])
    col = mix(col, rgb(26, 26, 26), seal)
    lip = line((c[:, 2] - 1.40) * 0.1, 0.0016, t.m)
    return col * (1 - 0.35 * lip)[:, None], 0.52 + 0.18 * seal, -0.0010 * lip + 0.0012 * seal


def metal(t, base, rough, chips=0.5, bare=(142, 144, 146)):
    c = t.c * 1.0
    n = N2.layers(t.p, 14.0, 4)
    col = np.broadcast_to(rgb(*base), c.shape).astype(np.float32) * (1 + 0.03 * n)[:, None]
    edge = smooth(0.0010, 0.0040, t.ridge) * smooth(-0.35, 0.35, N1(t.p, 60.0) + 0.3)
    col = mix(col, rgb(*bare), chips * edge)
    grime = smooth(-0.0005, -0.004, t.ridge)
    col = mix(col, rgb(26, 24, 21), 0.45 * grime + 0.06 * smooth(0.1, 0.6, n))
    streak = smooth(0.35, 0.65, N3(t.p * V(1, 0.12, 1), 70.0))
    return mix(col, col * 0.95, streak), np.clip(rough - 0.18 * chips * edge + 0.10 * grime, 0.2, 1), 0.00008 * N1(t.p, 300.0)


def seat_metal(t):
    col, rough, h = metal(t, (74, 78, 78), 0.55, 0.05)
    p = t.p
    outer = np.abs(np.abs(p[:, 0]) - 0.256) < 0.004
    # Warning plates on both sides: a red triangle on its point, and lines too small to read.
    y, z = p[:, 1] + 0.27, p[:, 2] + 0.14
    tri = np.maximum(y - 0.030, np.abs(z) * 1.732 - (y + 0.045) * 1.0)
    on = outer & (np.abs(y) < 0.09) & (np.abs(z) < 0.09)
    col = np.where((on & (tri < 0.0))[:, None], rgb(158, 30, 24), col)
    col = np.where((on & (np.abs(tri) < 0.0028))[:, None], rgb(214, 212, 204), col)
    lines = outer & (np.abs(y + 0.07) < 0.018) & (np.abs(z) < 0.055)
    text = (np.mod(y * 200, 1.0) < 0.5) & (N1(p * V(1, 40, 1), 160.0) > -0.25)
    col = np.where(lines[:, None], np.where(text[:, None], rgb(28, 28, 28), rgb(206, 196, 128)), col)
    return col, rough, h


def cushion(t):
    col, rough, h = fabric(t, rgb(66, 72, 54), 0.45)
    return col, rough, h


def container(t):
    col, rough, h = fabric(t, rgb(80, 84, 64), 0.4)
    y = np.abs(t.p[:, 1] - 0.72)
    return *stitched(t, y, col, h)[:1], rough, stitched(t, y, col, h)[1]


def stripes(t):
    """Yellow and black, wound round the handle."""
    p = t.p
    k = np.mod((p[:, 1] + p[:, 2] + 0.6 * p[:, 0]) / 0.030, 1.0)
    s = max(0.03, 0.5 * t.m / 0.030)
    black = smooth(0.5 - s, 0.5 + s, k) * smooth(1.0, 1.0 - s, k)
    col = mix(np.broadcast_to(rgb(214, 162, 22), p.shape), rgb(24, 24, 24), black)
    return col * (1 - 0.12 * smooth(0, 0.6, N2.layers(p, 30.0, 3)))[:, None], np.full(len(p), 0.45), np.zeros(len(p))


def raft(t):
    p = t.p
    col = np.broadcast_to(rgb(206, 104, 18), p.shape).astype(np.float32) * (1 + 0.05 * N2.layers(p, 8.0, 3))[:, None]
    a = np.arctan2(p[:, 0] / 0.42, p[:, 2] / 0.7)
    seam = smooth(0.030, 0.018, np.abs(np.mod(a / (2 * math.pi) * 8, 1.0) - 0.5))
    low = smooth(0.10, 0.08, p[:, 1])
    col = mix(col, rgb(34, 36, 38), low)
    return col * (1 - 0.2 * seam)[:, None], np.full(len(p), 0.42), 0.0012 * seam


def lobe(t):
    c = t.c
    col = np.broadcast_to(rgb(222, 96, 16), c.shape).astype(np.float32) * (1 + 0.05 * N2.layers(c, 3.0, 3))[:, None]
    crease = smooth(0.25, 0.6, N1(c * V(1, 5, 1), 2.4))
    return col * (1 - 0.10 * crease)[:, None], np.full(len(c), 0.45), -0.0012 * crease


FLAT = {"steel": ((118, 121, 121), 0.42, 0.06), "darkmetal": ((42, 44, 45), 0.46, 0.45), "boxgrey": ((96, 100, 98), 0.5, 0.08), "burnt": ((92, 84, 76), 0.42, 0.35)}


def paint(mat, t):
    made = {"flightsuit": flight_suit, "gsuit": g_suit, "webbing": webbing, "helmet55": helmet, "mask": mask, "seatmetal": seat_metal, "cushion": cushion, "container": container,
            "stripes": stripes, "raft": raft, "lobe": lobe}
    c, n = t.c, len(t.c)
    none = np.zeros(n)
    if mat in made:
        col, rough, h = made[mat](t)
    elif mat in FLAT:
        base, rough, chips = FLAT[mat]
        col, rough, h = metal(t, base, rough, chips, (186, 186, 184))
        if mat == "burnt":
            soot = smooth(-0.30, -0.52, t.p[:, 1])
            col = mix(col, rgb(24, 21, 19), 0.8 * soot)
    elif mat == "vestcloth":
        col, rough, h = fabric(t, rgb(78, 83, 60), 0.3)
        mesh = np.sin(t.p[:, 0] * 2 * math.pi / 0.0050) * np.sin(t.p[:, 1] * 2 * math.pi / 0.0050) * float(smooth(0.0022, 0.0012, t.m))
        col, h = col * (1 + 0.10 * mesh)[:, None], h + 0.0003 * mesh
        col, h = stitched(t, np.abs(eg.vest(c, t.w)) - 0.007, col, h)
    elif mat == "preserver":
        col, rough, h = fabric(t, rgb(62, 68, 50), 0.3)
    elif mat == "leatherpad":
        col = np.broadcast_to(rgb(34, 33, 31), c.shape) * (1 + 0.12 * N2.layers(t.p, 40.0, 3))[:, None]
        rough, h = np.full(n, 0.55), 0.0002 * N1(t.p, 260.0)
    elif mat == "raftfloor":
        col, rough, h = np.broadcast_to(rgb(58, 62, 64), c.shape) * (1 + 0.08 * N2.layers(t.p, 9.0, 3))[:, None], np.full(n, 0.55), none
    elif mat == "yellow":
        col, rough, h = np.broadcast_to(rgb(210, 160, 24), c.shape).copy(), np.full(n, 0.5), none
    elif mat == "rubber":
        col = np.broadcast_to(rgb(44, 46, 45), c.shape) * (1 + 0.08 * N2.layers(t.p, 30.0, 3))[:, None]
        col = mix(col, rgb(92, 94, 90), 0.35 * smooth(0.0002, 0.0010, t.ridge))
        rough, h = np.full(n, 0.62), none
    elif mat == "visor":
        col = np.broadcast_to(rgb(14, 15, 17), c.shape) * (1 + 0.04 * N2(c, 3.0))[:, None]
        scratch = smooth(0.55, 0.7, N1(c * V(1, 9, 1), 6.0))
        col, rough, h = mix(col, rgb(50, 52, 54), 0.10 * scratch), 0.09 + 0.06 * scratch, none
    elif mat == "flightglove":
        col, rough, h, _ = base_paint("glove", t)
        sage = rgb(84, 92, 72)
        inside = smooth(-0.1, 0.35, (t.n * pp.palm_side(t)).sum(1))
        col = mix(sage * (1 + 0.10 * N2.layers(c, 4.0, 4))[:, None], rgb(128, 126, 116), inside * 0.9)
    elif mat == "blackboot":
        col, rough, h, _ = base_paint("boot", t)
        grey = col.mean(1, keepdims=True)
        col, rough = grey * V(0.36, 0.355, 0.35), rough - 0.38
        col = mix(col, rgb(92, 82, 66), 0.30 * smooth(0.6, 0.0, c[:, 1]) * smooth(-0.2, 0.5, N3.layers(c, 2.6, 4)))
    elif mat == "blacklace":
        col, rough, h = np.broadcast_to(rgb(24, 24, 24), c.shape).copy(), np.full(n, 0.85), none
    else:
        return base_paint(mat, t)
    return np.clip(col, 6, 238), np.clip(rough, 0.07, 1.0), h, none
