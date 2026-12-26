"""The fighter pilot of `escape.py` and what leaves the jet with them. The helmet and the seat come from
`escape_models.py`, everything else is original geometry on the CC0 MakeHuman body. Places on the body are canonical
decimetres, as in `people_gear.py`; the seat, the kit and the raft are in metres about the pilot's hips. ESTIMATED: every size of the equipment, by eye from public photographs."""

from __future__ import annotations

import math

import numpy as np

import escape_models as em
import people_body as pb
import people_gear as pg
import people_kit as pk
from people_body import along, arm_part, collar, forearm
from people_gear import DM, flat, halves, largest, mirror, rect, sweep
from people_kit import JOINT, V, Mesh, block, lathe, smooth, spline, tube, unit

M = "macrodetails/"
PILOT = pb.Look("Pilot", 1.80, {
    M + "caucasian-male-young": 0.75, M + "african-male-young": 0.15, M + "asian-male-young": 0.10, M + "universal-male-young-maxmuscle-averageweight": 0.45,
    M + "height/male-young-averagemuscle-averageweight-maxheight": 0.12, "head/head-rectangular": 0.25, "chin/chin-width-incr": 0.2, "neck/neck-scale-horiz-incr": 0.3},
    (190, 138, 112), (52, 38, 28), 0.3, "coverall", iris=(74, 92, 96), curl=(26, 36, 22), thumb=(8, 14, 16), seed=41, stubble=0.4)
SEAT, KIT, RAFT, LOBES = (pb.Look(n, 1.0, {}, (120, 120, 120), (0, 0, 0), 0.0, "") for n in ("Seat", "Kit", "Raft", "Lobes"))
LOOKS = [PILOT, SEAT, KIT, RAFT, LOBES]
BUDGET = {"Pilot": (33500, 7800, 1200), "Seat": (26000, 12000, 700), "Kit": (900, 340, 60), "Raft": (2200, 700, 130), "Lobes": (900, 300, 60)}


# --------------------------------------------------------------------------
# Layers on the flight suit: metres inside the border
# --------------------------------------------------------------------------
def leg_of(w, side):
    s = "L" if side > 0 else "R"
    return w[:, JOINT["Thigh" + s]] + w[:, JOINT["Shin" + s]] + w[:, JOINT["Foot" + s]]


def around(c):
    """Angle round a leg from its front towards the outside, for the left leg; the right one is mirrored."""
    x = np.abs(c[:, 0])
    mid = np.interp(c[:, 1], [-7.4, -3.7, -0.3], [2.18, 1.58, 1.12])
    return np.arctan2(x - mid, c[:, 2] - np.interp(c[:, 1], [-7.4, -3.7, -0.3], [-0.05, 0.25, 0.2]))


def g_suit(c, w):
    """Anti-G suit: thighs, shins and belly, with the knees and the fork left open."""
    a = np.abs(around(c))
    leg = np.maximum(leg_of(w, 1), leg_of(w, -1))
    thigh = np.minimum(DM * (c[:, 1] + 2.72), DM * (-0.62 - 0.75 * smooth(0.9, 0.2, np.abs(c[:, 0])) - c[:, 1]))
    shin = np.minimum(DM * (c[:, 1] + 6.75), DM * (-4.42 - c[:, 1]))
    # Side straps join the two past the knee.
    strap = np.minimum(DM * 0.8 * (0.42 - np.abs(np.abs(around(c)) - 1.75)), DM * np.minimum(c[:, 1] + 5.2, -2.0 - c[:, 1]))
    legs = np.where(leg > 0.5, np.maximum(np.maximum(thigh, shin), np.where(a > 0, strap, -1)), -1.0)
    belly = np.where(arm_part(w) < 0.3, np.minimum(DM * (c[:, 1] + 0.05), DM * (1.75 - c[:, 1])), -1.0)
    hip = np.where((np.abs(c[:, 0]) > 1.05) & (arm_part(w) < 0.3), np.minimum(DM * (np.abs(c[:, 0]) - 1.05), DM * np.minimum(c[:, 1] + 1.0, 0.5 - c[:, 1])), -1.0)
    return np.maximum.reduce([legs, belly, hip])


def vest(c, w):
    """Survival vest: open in front along the zip, deep arm holes."""
    neck = -DM * (collar(c) + 0.55 + 0.95 * smooth(0.2, 1.0, c[:, 2]) * smooth(1.0, 0.0, np.abs(c[:, 0])))
    front = np.where(c[:, 2] > 0.3, DM * (np.abs(c[:, 0]) - 0.10), 1.0)
    return np.minimum.reduce([neck, 0.16 * (0.26 - arm_part(w)), DM * (c[:, 1] - 1.75), front])


def torso_straps(c, w):
    """Harness: over the shoulders, across chest and back, and down to the legs."""
    x, y = np.abs(c[:, 0]), c[:, 1]
    body = arm_part(w) < 0.42
    line = np.interp(y, [-0.6, 1.2, 3.0, 4.6, 5.3], [1.55, 1.15, 0.92, 1.10, 1.24])
    up = np.where(body & (y > -0.4), DM * (0.235 - np.abs(x - line)), -1.0)
    chest = np.where(body & (c[:, 2] > 0.3) & (x < 1.05), DM * (0.215 - np.abs(y - 3.72)), -1.0)
    back = np.where(body & (c[:, 2] < 0.2) & (x < 1.05), DM * (0.22 - np.abs(np.abs(y - 3.9) - 0.75 * x)), -1.0)
    waist = np.where(body, DM * (0.21 - np.abs(y - 1.55)), -1.0)
    return np.maximum.reduce([up, chest, back, waist])


def leg_straps(c, w):
    """Slanted round the top of each thigh."""
    leg = np.maximum(leg_of(w, 1), leg_of(w, -1))
    out = np.abs(c[:, 0])
    return np.where(leg > 0.35, DM * (0.215 - np.abs(c[:, 1] + 1.55 - 0.72 * (out - 1.0))), -1.0)


def shin_pocket(c, w, side):
    s = np.where(leg_of(w, side) > 0.5, 1.0, -1.0)
    a = around(c) * 0.72
    return np.minimum(rect(a - 0.12, c[:, 1] + 5.55, 0.48, 0.72), s)


def thigh_pocket(c, w, side):
    s = np.where(leg_of(w, side) > 0.5, 1.0, -1.0)
    a = around(c) * 0.95
    return np.minimum(rect(a - 0.55, c[:, 1] + 1.78, 0.56, 0.62), s)


def sleeve_pocket(c, w):
    """For pens, on the left upper arm."""
    t = along(c, pb.SHOULDER, pb.ELBOW)
    d = unit(pb.ELBOW - pb.SHOULDER)
    n = unit(np.cross(d, V(0, 0, 1)))
    out = (c - pb.SHOULDER) @ (n if n[0] > 0 else -n)
    q = (c - pb.SHOULDER) @ unit(np.cross(d, n))
    return np.where((c[:, 0] > 0) & (out > 0) & (arm_part(w) > 0.5), rect(q, (t - 0.60) * 2.3, 0.34, 0.50), -1.0)


# --------------------------------------------------------------------------
# Helmet, visor and mask, canonical decimetres
# --------------------------------------------------------------------------
def brow(a):
    """Lower edge of the shell, `a` from the front: over the brows, down along the cheeks and round the nape."""
    a = abs(pg.wrap(a))
    return 7.86 - 1.42 * smooth(0.80, 1.16, a) + 0.30 * smooth(1.9, 2.7, a)


def turned(profile, n, at, to) -> Mesh:
    """A lathe whose axis runs from `at` towards `to`."""
    m = lathe(profile, n)
    y = unit(V(*to))
    x = unit(np.cross(y, V(0.2, 0.3, 1.0)))
    m.p = m.p @ np.stack([x, y, np.cross(x, y)], 0) + V(*at)
    return pk.outward(m)


def hose(body: pb.Body, head: pg.Head) -> tuple[Mesh, Mesh]:
    """Ribbed oxygen hose from the mask to its connector on the harness, and that connector."""
    a = em.OUTLET * head.k + head.o
    end = body.at((0.86, 3.30, 1.45)) + V(0.004, 0.0, 0.062)
    pts = [a, a + V(0.001, -0.034, 0.026), body.at((0.06, 5.25, 1.2)) + V(0.004, 0.0, 0.110), body.at((0.32, 4.35, 1.5)) + V(0.004, 0, 0.082), end + V(-0.004, 0.045, 0.008), end]
    path = spline(pts, 18)
    n = len(path)
    r = 0.0128 + 0.0021 * np.where(np.arange(n) % 2 == 0, 1.0, -1.0)
    m = tube(path, r, 12)
    top, low = a[1] - 0.012, end[1] + 0.13
    h = smooth(low, top, m.p[:, 1])
    m.c = m.p / DM
    m.w = np.zeros((len(m.p), len(pk.JOINTS)))
    m.w[:, JOINT["Head"]], m.w[:, JOINT["Chest"]] = h, 1 - h
    joint = pk.join([block((0.046, 0.030, 0.038), 0.006, end), turned([(0, 0), (0.019, 0), (0.019, 0.026), (0.015, 0.030), (0, 0.030)], 14, end + V(0, 0.010, 0), (0, 1, 0)),
                     block((0.030, 0.060, 0.010), 0.003, end + V(0, -0.03, -0.012))])
    joint.c = joint.p / DM
    return m, joint.rigid("Chest")


# --------------------------------------------------------------------------
# The pilot
# --------------------------------------------------------------------------
def pilot(base: pk.Base, body: pb.Body, cloth: Mesh) -> list[pg.Part]:
    skin, head = pg.Skin(base), pg.Head(body)
    parts: list[pg.Part] = []
    c, w = cloth.c, cloth.w

    def add(*a, **k):
        parts.append(pg.Part(*a, **k))
        return parts[-1]

    pressed = np.full(len(c), -1.0)

    def sewn(field, *a, **k):
        nonlocal pressed
        pressed = np.maximum(pressed, field)
        return pk.patch(cloth, field, *a, **k)

    def place(x, y, z=None):
        d = np.linalg.norm(c[:, :2] - V(x, y), axis=1) + (0 if z is None else np.abs(c[:, 2] - z)) + 9 * ((c[:, 2] < 0.3) if z is None else 0)
        d = d + 9 * (arm_part(w) > 0.4)
        i = np.argsort(d)[:12]
        return cloth.p[i].mean(0), unit(cloth.normals()[i].mean(0))

    # G-suit, vest and harness lie over each other.
    add("g suit", halves(sewn(g_suit(c, w), 0.0085, 0.006, soft=5)), "gsuit", (3600, 900, 170))
    add("vest", halves(sewn(vest(c, w), 0.010, 0.006, soft=10)), "vestcloth", (1700, 420, 90))
    for f, n, count in ((torso_straps(c, w), "straps", (2300, 520, 60)), (leg_straps(c, w), "leg straps", (700, 160, 20))):
        add(n, flat(largest(sewn(f, 0.0205 if n == "straps" else 0.0155, 0.0035, soft=8), 24)), "webbing", count, 1.0)
    for s in (1, -1):
        add("shin pocket", flat(sewn(shin_pocket(c, w, s), 0.018, 0.006, soft=8)), "gsuit", (260, 60, 0))
        add("thigh pocket", flat(sewn(thigh_pocket(c, w, s), 0.017, 0.006, soft=8)), "gsuit", (260, 60, 0))
    add("pen pocket", flat(sewn(sleeve_pocket(c, w), 0.007, 0.004, soft=6)), "flightsuit", (160, 40, 0))
    for n in "LR":
        cuff = np.where(w[:, JOINT["Forearm" + n]] + w[:, JOINT["Hand" + n]] > 0.5, DM * 2.9 * (0.050 - np.abs(forearm(c, w) - 0.89)), -1.0)
        add("cuff", flat(pk.patch(cloth, cuff, 0.006, 0.003, soft=3)), "flightsuit", (180, 40, 0))
    add("collar", flat(pg.neck_collar(body, skin)), "flightsuit", (520, 130, 20))

    # The suit itself. It gives way under every layer.
    edge = np.minimum.reduce([-DM * (collar(c) - 0.20), -DM * 3 * (forearm(c, w) - 0.93), DM * (c[:, 1] + 6.75)])
    under = cloth.copy()
    under.p = under.p - cloth.normals() * (0.007 * smooth(0.002, 0.010, pressed))[:, None]
    under, _ = pk.clip(under, edge)
    suit = halves(pk.weld(under))
    q = np.abs(suit.c) * V(1, 0, 0) + suit.c * V(0, 1, 1)
    near = np.min([np.linalg.norm(q - j, axis=1) / k for j, k in ((pb.ELBOW, 0.8), (pb.KNEE, 0.9), (pb.SHOULDER, 1.0), (pb.HIP, 1.3))], axis=0)
    parts.insert(0, pg.Part("suit", suit, "flightsuit", (7600, 1700, 330), keep=0.45 + 0.4 * smooth(1.3, 0.7, near)))

    # Pouches on the vest and the life preserver's packs under the arms.
    def pouch(name, at, n, size, mat, count, joint="Chest", tilt=0.0, lid=True):
        up = unit(V(0, 1, 0) - n * n[1])
        r = np.stack([np.cross(up, n), up, n], 1) @ pk.turn((0, 0, 1), tilt)
        m = [block(size, 0.35 * min(size))]
        if lid:
            m.append(block((size[0] * 1.04, size[1] * 0.40, size[2] * 0.30), 0.003, (0, size[1] * 0.32, size[2] * 0.42)))
            m.append(lathe([(0, 0), (0.005, 0), (0.005, 0.003), (0, 0.004)], 8).moved(pk.turn((1, 0, 0), 90), (0, size[1] * 0.17, size[2] * 0.57)))
        m = pk.join(m)
        m.c = m.p / DM
        m.p = m.p @ r.T + at + n * (0.45 * size[2] + 0.010)
        return add(name, flat(m.rigid(joint)), mat, count)

    for x, y, size in ((-0.62, 2.55, (0.082, 0.105, 0.034)), (0.55, 2.45, (0.078, 0.095, 0.032)), (-0.55, 4.25, (0.062, 0.075, 0.026))):
        pouch("pouch", *place(x, y), size, "vestcloth", (200, 60, 12))
    at, n = place(0.60, 4.55)
    radio = pouch("radio", at, n, (0.056, 0.115, 0.032), "vestcloth", (220, 60, 12))
    del radio
    for s in (1, -1):
        at, n = place(s * 1.55, 2.75, 0.25)
        n = unit(V(s, 0, 0.18))
        pouch("life preserver", at, n, (0.150, 0.190, 0.052), "preserver", (240, 80, 16), lid=False)
        # Beaded handle that inflates it.
        a = at + n * 0.055 + V(0, -0.09, 0.04)
        add("handle", flat(tube(spline([a, a + V(s * 0.006, -0.028, 0.012), a + V(s * 0.006, -0.040, 0.030), a + V(0, -0.012, 0.044)], 4), 0.0045, 6).rigid("Chest")), "yellow", (90, 30, 0))
        # Riser fitting on the collar bone, chest and hip buckles.
        for x, y, size, joint in ((1.00, 4.98, (0.050, 0.062, 0.017), "Chest"), (0.24, 3.72, (0.036, 0.052, 0.014), "Chest"), (1.22, 1.55, (0.055, 0.046, 0.015), "Hips")):
            at, n = place(s * x, y)
            up = unit(V(0, 1, 0) - n * n[1])
            r = np.stack([np.cross(up, n), up, n], 1)
            b = [block(size, 0.004), block((size[0] * 0.55, size[1] * 0.35, size[2] * 1.7), 0.003), turned([(0, 0), (0.007, 0), (0.007, 0.004), (0, 0.004)], 10, (0, -size[1] * 0.3, size[2] * 0.5), (0, 0, 1))]
            m = pk.join(b)
            m.c = m.p / DM
            m.p = m.p @ r.T + at + n * (0.022 + size[2] * 0.4)
            add("buckle", flat(m.rigid(joint)), "steel", (150, 44, 0))

    # Hose of the G-suit on the left hip.
    a, b = body.at((1.62, 0.95, 0.75)) + V(0.026, 0, 0.012), body.at((1.95, -1.1, 0.35)) + V(0.062, 0, 0.0)
    path = spline([a, a + V(0.040, -0.02, 0.016), 0.5 * (a + b) + V(0.036, 0, 0.012), b], 14)
    m = tube(path, 0.0125 + 0.0014 * np.where(np.arange(len(path)) % 2 == 0, 1, -1), 10)
    m.c = m.p / DM
    add("g hose", flat(m.rigid("Hips")), "rubber", (900, 200, 0))

    # Boots.
    boot = pg.Boot(base)
    for s in (1, -1):
        for name, m, count in (("upper", boot.upper, (900, 200, 26)), ("sole", boot.sole, (300, 80, 12)), ("laces", boot.laces, (256, 0, 0))):
            f = boot.fitted(m, body, s)
            f.c = m.c
            u = flat(m)
            f.uv = u.uv if s > 0 else u.uv[:, ::-1]
            add("boot " + name, f, {"upper": "blackboot", "sole": "sole", "laces": "blacklace"}[name], count, 0.95, "boot " + name)

    # Gloves over the cuffs.
    m = skin.cut(body, skin.hand, body.v)
    m, _ = pk.clip(m, DM * 3 * (forearm(m.c, m.w) - 0.93))
    k = smooth(1.0, 0.86, forearm(m.c, m.w))
    m.p = pk.relax(m.p, m.t, 2) + m.normals() * (0.0016 + 0.006 * k)[:, None]
    keep = smooth(1.0, 1.3, forearm(m.c, m.w))
    for s in (1, -1):
        add("hand", mirror(m, s), "flightglove", (1500, 330, 40), 1.4, "hand glove", keep)

    # The face shows between visor, mask and shell; the skull does not.
    m = pg.lips_shut(skin.cut(body, skin.head))
    m, _ = pk.clip(m, np.minimum.reduce([DM * (7.98 - m.c[:, 1]), DM * (m.c[:, 1] - 5.45), DM * (collar(m.c) + 0.14 - 0.22 * smooth(0.9, 0.2, m.c[:, 2]))]))
    add("head", m, "skin", (1900, 420, 60), 1.2)
    # Thick enough that nothing of the skull shows through.
    whole = em.helmet()
    worn = pk.metric(head(whole))
    worn.place = whole.place
    add("helmet", worn, "helmet", (9000, 2200, 330), 1.5).coarse(head(em.fewer(whole, 320, block=0.12)))
    tubes, joint = hose(body, head)
    add("hose", flat(tubes), "rubber", (2100, 420, 34), 0.9)
    add("connector", flat(joint), "steel", (240, 70, 0))
    return parts


# --------------------------------------------------------------------------
# The seat. Metres, hips at the origin, back along -Z.
# --------------------------------------------------------------------------
def solid(parts: list[Mesh]) -> Mesh:
    m = pk.join(parts)
    m.c = m.p.copy()
    return m.rigid("Hips")


# Triangles of the pieces by paint, for the first two levels.
SEAT_COUNTS = {"seatmetal": (9000, 3600), "cushion": (3000, 1000), "wellmetal": (1700, 600), "steel": (3000, 800), "webbing": (2600, 600)}
# What is left of a piece far away: its largest bodies, and their triangles.
SEAT_FAR = {0: (2, 90), 1: (2, 60), 5: (3, 70), 6: (2, 270)}


def largest_bodies(m: Mesh, n: int) -> Mesh:
    g = em.groups(m)
    return em.only(m, np.isin(g, np.argsort(-np.bincount(g))[:n]))


def seat() -> list[pg.Part]:
    parts = []
    for k, (mat, m) in enumerate(em.seat()):
        p = pg.Part(f"seat {k}", flat(solid([m])), mat, (*SEAT_COUNTS.get(mat, (1500, 330)), 0), 0.75)
        p.mesh.crisp = True
        if k in SEAT_FAR:
            n, count = SEAT_FAR[k]
            p.coarse(solid([em.fewer(largest_bodies(m, n), count, block=0.016)]))
        parts.append(p)
    return parts


def kit() -> list[pg.Part]:
    """Survival kit that hangs on its line. Origin at the ring on top."""
    box = [block((0.37, 0.12, 0.32), 0.028, (0, -0.10, 0)), block((0.375, 0.022, 0.325), 0.008, (0, -0.045, 0))]
    straps = [block((0.034, 0.130, 0.328), 0.005, (x, -0.10, 0)) for x in (-0.11, 0.11)] + [block((0.378, 0.128, 0.034), 0.005, (0, -0.10, 0))]
    ring = [tube([(0.022 * math.cos(a), -0.012 + 0.022 * math.sin(a), 0) for a in np.linspace(0, 2 * math.pi, 15)], 0.0035, 6, caps=False)]
    return [pg.Part("box", flat(solid(box)), "container", (170, 90, 28)), pg.Part("straps", flat(solid(straps)), "webbing", (130, 90, 24)), pg.Part("ring", flat(solid(ring)), "steel", (170, 40, 0))]


def raft() -> list[pg.Part]:
    """One-man raft, inflated. Origin in the middle of the floor; it is long along Z."""
    n, k = 44, 12
    rows = []
    for a in np.arange(n) * 2 * math.pi / n:
        # Narrow at the feet.
        x, z = 0.40 * math.sin(a) * (1 - 0.22 * smooth(-0.2, 1.0, math.cos(a))), 0.70 * math.cos(a)
        out = unit(V(math.sin(a) / 0.42, 0, math.cos(a) / 0.70))
        r = 0.128 + 0.018 * float(smooth(0.2, -0.9, math.cos(a))) + 0.0025 * math.cos(11 * a)
        rows.append([V(x, 0.10, z) + r * (math.cos(b) * out + math.sin(b) * V(0, 1, 0)) for b in np.arange(k) * 2 * math.pi / k])
    ring = pk.grid([*rows, rows[0]], close=True)
    a = np.arange(28) * 2 * math.pi / 28
    disc = [[(0.43 * f * math.sin(q) * (1 - 0.22 * float(smooth(-0.2, 1.0, math.cos(q)))), 0.02 + 0.018 * math.sin(9 * f + 2 * q) * f * (1 - f) * 4, 0.73 * f * math.cos(q)) for q in a] for f in (0, 0.2, 0.4, 0.6, 0.8, 1.0)]
    floor = pk.grid(disc, close=True)
    line = tube([(0.555 * math.sin(q) * (1 - 0.18 * float(smooth(-0.2, 1.0, math.cos(q)))), 0.14 + 0.018 * math.cos(16 * q), 0.835 * math.cos(q)) for q in np.linspace(0, 2 * math.pi, 65)], 0.005, 5, caps=False)
    return [pg.Part("ring", flat(solid([ring])), "raft", (1000, 420, 88), 0.6), pg.Part("floor", flat(solid([floor])), "raftfloor", (280, 110, 26), 0.4), pg.Part("line", flat(solid([line])), "webbing", (640, 160, 0), 0.4)]


def lobes(body: pb.Body) -> list[pg.Part]:
    """The life preserver, inflated: a lobe on each side of the chest that meets the other behind the neck."""
    parts = []
    for s in (1, -1):
        pts = [body.at((s * 1.30, 2.60, 0.95)) + V(s * 0.05, 0, 0.075), body.at((s * 0.95, 3.70, 1.35)) + V(s * 0.035, 0, 0.088), body.at((s * 0.85, 4.80, 1.0)) + V(s * 0.03, 0.03, 0.085),
               body.at((s * 0.95, 5.50, 0.35)) + V(s * 0.028, 0.085, 0.015), body.at((s * 0.45, 5.65, -0.55)) + V(0, 0.070, -0.055), body.at((0, 5.6, -0.7)) + V(0, 0.075, -0.075)]
        path = spline(pts, 5)
        t = np.linspace(0, 1, len(path))
        r = 0.088 * np.clip(np.sin(math.pi * np.clip(t * 0.86 + 0.09, 0, 1)), 0.35, 1) ** 0.6
        m = tube(path, r * (1 - 0.25 * smooth(0.55, 0.9, t)), 14)
        m.c = m.p / DM
        parts.append(pg.Part("lobe", flat(m.rigid("Chest")), "lobe", (440, 140, 28)))
    return parts
