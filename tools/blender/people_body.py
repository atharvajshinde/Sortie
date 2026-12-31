"""Bodies and clothes for `people.py`: who the six people are, their shapes, and cloth with real folds."""

from __future__ import annotations

from dataclasses import dataclass, field

import bpy
import numpy as np

import people_kit as pk
from people_kit import JOINT, JOINTS, Mesh, V, smooth, unit

SOLE_M = 0.030  # Boots lift the foot by this much.

M = "macrodetails/"
FIT_M, FIT_F = f"{M}universal-male-young-", f"{M}universal-female-young-"


@dataclass
class Look:
    """One person. `shape` lists MakeHuman targets and their strength; the face ones are there only to make six
    different, invented faces."""

    name: str
    height_m: float
    shape: dict
    skin: tuple  # sRGB of the cheek.
    hair: tuple
    age: float  # 0 young to 1 old: lines and grey.
    outfit: str
    iris: tuple = (70, 46, 30)
    curl: tuple = (15, 24, 14)
    thumb: tuple = (5, 10, 10)
    seed: int = 1
    woman: bool = False
    stubble: float = 0.0
    gear: dict = field(default_factory=dict)


GRIP = {"curl": (60, 78, 44), "thumb": (16, 30, 34)}

LOOKS = [
    Look("Marshaller", 1.80, {
        M + "african-male-young": 1.0, FIT_M + "maxmuscle-averageweight": 0.35, M + "height/male-young-averagemuscle-averageweight-maxheight": 0.10,
        "head/head-rectangular": 0.35, "chin/chin-width-incr": 0.25, "nose/nose-scale-depth-incr": 0.2, "cheek/*-cheek-bones-incr": 0.4,
        "eyebrows/eyebrows-trans-forward": 0.4, "neck/neck-scale-horiz-incr": 0.3},
        (96, 62, 44), (16, 13, 12), 0.15, "vest", seed=3, stubble=0.35, **GRIP),
    Look("CrewChief", 1.84, {
        M + "caucasian-male-young": 0.45, M + "caucasian-male-old": 0.55, FIT_M + "averagemuscle-maxweight": 0.42, FIT_M + "maxmuscle-averageweight": 0.25,
        M + "height/male-young-averagemuscle-averageweight-maxheight": 0.16, "head/head-square": 0.5, "nose/nose-hump-incr": 0.4,
        "nose/nose-scale-vert-incr": 0.25, "chin/chin-prominent-incr": 0.3, "mouth/mouth-laugh-lines-in": 0.5, "eyes/*-eye-bag-incr": 0.35,
        "eyes/*-eye-height2-decr": 0.3},
        (205, 152, 126), (122, 116, 108), 0.8, "coverall", iris=(88, 110, 122), seed=5, stubble=0.5),
    Look("Mechanic", 1.63, {
        M + "asian-female-young": 1.0, FIT_F + "averagemuscle-minweight": 0.15, M + "height/female-young-averagemuscle-averageweight-minheight": 0.05,
        "head/head-oval": 0.5, "nose/nose-scale-horiz-decr": 0.2, "mouth/mouth-upperlip-volume-incr": 0.25, "chin/chin-width-decr": 0.2},
        (214, 168, 138), (22, 18, 18), 0.0, "coverall", iris=(52, 34, 24), seed=8, woman=True),
    Look("Technician", 1.74, {
        M + "caucasian-male-young": 0.55, M + "african-male-young": 0.25, M + "asian-male-young": 0.20, FIT_M + "averagemuscle-minweight": 0.25,
        "head/head-triangular": 0.3, "nose/nose-hump-incr": 0.3, "nose/nose-scale-horiz-incr": 0.2, "eyebrows/eyebrows-trans-down": 0.4,
        "mouth/mouth-lowerlip-volume-incr": 0.3, "chin/chin-cleft-incr": 0.4},
        (168, 116, 86), (28, 21, 17), 0.25, "utility", iris=(66, 44, 26), seed=12, stubble=0.8),
    Look("Loader", 1.71, {
        M + "caucasian-female-young": 0.9, M + "african-female-young": 0.1, FIT_F + "maxmuscle-averageweight": 0.55,
        M + "height/female-young-averagemuscle-averageweight-maxheight": 0.12, "head/head-round": 0.25, "nose/nose-point-up": 0.3,
        "cheek/*-cheek-volume-incr": 0.25, "mouth/mouth-scale-horiz-incr": 0.25, "chin/chin-prominent-incr": 0.2},
        (222, 172, 146), (112, 76, 44), 0.2, "rolled", iris=(84, 104, 76), seed=21, woman=True),
    Look("Guard", 1.88, {
        M + "african-male-young": 0.45, M + "caucasian-male-young": 0.55, FIT_M + "maxmuscle-averageweight": 0.6,
        M + "height/male-young-averagemuscle-averageweight-maxheight": 0.25, "head/head-rectangular": 0.5, "chin/chin-width-incr": 0.4,
        "chin/chin-height-incr": 0.2, "nose/nose-scale-vert-incr": 0.2, "eyebrows/eyebrows-trans-down": 0.5, "neck/neck-scale-horiz-incr": 0.4},
        (138, 94, 68), (20, 16, 14), 0.15, "guard", iris=(58, 38, 24), seed=30, stubble=0.45, curl=(22, 32, 18), thumb=(6, 12, 14)),
]


class Body:
    """A person's bare shape, used to hang clothes on. Metres, soles of the boots at height zero."""

    def __init__(self, base: pk.Base, look: Look):
        v = base.v.copy()
        for name, k in look.shape.items():
            for n in ([name.replace("*", s) for s in "lr"] if "*" in name else [name]):
                v = v + k * base.target(n)
        skin = np.unique([i for f in base.faces["body"] for i, _ in f])
        low, high = v[skin, 1].min(), v[skin, 1].max()
        k = (look.height_m - SOLE_M) / (high - low)
        feet = 0.5 * (base.bone(v, "foot.L") + base.bone(v, "foot.R"))
        v = (v - V(feet[0], low, feet[2])) * k + V(0, SOLE_M, 0)
        self.straight = v
        self.v = base.curl(v, look.curl, look.thumb)
        self.joints = base.joints(v)
        self.scale = k
        self.base, self.look = base, look

    def at(self, c):
        """Where a canonical point (decimetres) lies on this body."""
        d = np.linalg.norm(self.base.v[:13380] - V(*c), axis=1)
        i = np.argsort(d)[:6]
        w = 1.0 / (d[i] + 0.05) ** 2
        off = (self.straight[i] - self.base.v[i] * self.scale) * w[:, None]
        return V(*c) * self.scale + off.sum(0) / w.sum()


# --------------------------------------------------------------------------
# Places on the canonical body, decimetres
# --------------------------------------------------------------------------
SHOULDER, ELBOW, WRIST = V(1.68, 5.25, 0.15), V(3.13, 3.49, 0.13), V(4.29, 2.23, 1.97)
HIP, KNEE, ANKLE = V(1.08, -0.32, 0.23), V(1.58, -3.69, 0.32), V(2.20, -7.45, -0.01)


def mirrored(c):
    return np.asarray(c) * V(-1, 1, 1)


def along(c, a, b):
    """Position between two joints, 0 to 1, of either side."""
    q = np.abs(c[:, 0:1]) * V(1, 0, 0) + c * V(0, 1, 1)
    return (q - a) @ (b - a) / ((b - a) @ (b - a))


def arm_part(w):
    return sum(w[:, JOINT[n + s]] for n in ("UpperArm", "Forearm", "Hand", "Fingers") for s in "LR")


def forearm(c, w):
    """0 at the elbow, 1 at the wrist, more on the hand; -1 off the arm."""
    t = along(c, ELBOW, WRIST)
    return np.where(arm_part(w) > 0.5, t, -1.0)


def upper_arm(c, w):
    return np.where(arm_part(w) > 0.3, along(c, SHOULDER, ELBOW), -1.0)


def collar(c):
    """Above zero over the line where a collar sits: higher at the nape, and only round the neck."""
    return c[:, 1] - (5.62 + 0.10 * np.clip(0.3 - c[:, 2], -1.2, 1.2) + 2.0 * smooth(0.80, 1.5, np.abs(c[:, 0])))


# --------------------------------------------------------------------------
# Cloth
# --------------------------------------------------------------------------
# Millimetres of air between body and cloth: torso, sleeve, thigh, shin.
EASE = {"coverall": (20, 15, 20, 26), "utility": (17, 14, 19, 25), "vest": (17, 14, 19, 25), "rolled": (15, 12, 19, 25), "guard": (15, 14, 19, 25)}


def chest_front(c, w):
    return smooth(2.4, 3.0, c[:, 1]) * smooth(5.2, 4.7, c[:, 1]) * smooth(0.3, 0.7, c[:, 2]) * smooth(0.5, 0.2, arm_part(w))


def cloth(body: Body, frames=26) -> Mesh:
    """The clothes as one surface: the body without head, hands and feet, blown up by the air under the cloth and
    then dropped on the body by Blender's cloth solver with more cloth than body, so that it folds by itself."""
    base, look = body.base, body.look
    c, w = base.v, base.w
    drop = (collar(c) > 0.12) | (forearm(c, w) > 1.02) | (c[:, 1] < -7.62)
    quads = [[i for i, _ in f] for f in base.faces["body"]]
    quads = [f for f in quads if not drop[f].any()]
    used = np.unique(quads)
    index = np.full(len(c), -1)
    index[used] = np.arange(len(used))
    quads = [index[f].tolist() for f in quads]
    p, c, w = body.straight[used], c[used], w[used]
    t = np.array([t for f in quads for t in ((f[0], f[1], f[2]), (f[0], f[2], f[3]))])

    torso, sleeve, thigh, shin = (0.001 * e for e in EASE[look.outfit])
    leg = w[:, [JOINT[n + s] for n in ("Thigh", "Shin", "Foot") for s in "LR"]].sum(1)
    low = smooth(-3.0, -4.6, c[:, 1])
    ease = torso + (sleeve - torso) * arm_part(w) + ((thigh + (shin - thigh) * low) - torso) * leg
    # Cloth hides the forms of the body and hangs straight from the seat and the chest.
    chest = chest_front(c, w)
    flat = pk.relax(pk.relax(p, t, 22), t, 50, 1.0 - chest)
    # The base mesh has rings round the breasts. Even them out, or pockets placed there would be bent.
    c = pk.relax(c, t, 300, 1.0 - chest)
    n = unit(pk.relax(pk.normals(flat, t), t, 8))
    room = pk.relax(((p - flat) * n).sum(1)[:, None], t, 10)[:, 0]
    # A jacket lies on the shoulder; only below it is there air in the sleeve.
    top = np.linalg.norm(np.abs(c) * V(1, 0, 0) + c * V(0, 1, 1) - (SHOULDER + V(-0.15, 0.35, 0)), axis=1)
    ease = ease * (1 - 0.65 * smooth(1.7, 0.7, top))
    start = flat + n * (ease + np.maximum(room, 0))[:, None]
    start = pk.relax(start, t, 3)

    # Cuffs, belt, collar and trouser ends hold on to the body.
    cuff = smooth(0.93, 0.99, forearm(c, w))
    end = smooth(-7.15, -7.4, c[:, 1])
    belt = smooth(0.16, 0.05, np.abs(c[:, 1] - 1.05)) * (arm_part(w) < 0.2) * (0.55 if look.outfit == "coverall" else 0.9)
    neck = smooth(-0.28, -0.05, collar(c))
    hold = np.maximum.reduce([cuff, end, belt, neck])
    tight = 0.45 * np.maximum(cuff, np.maximum(end, 0.7 * belt))
    start -= n * (ease * tight)[:, None]

    faces, (start, c, w, hold) = pk.subdivided(quads, [start, c, w, hold[:, None]])
    settled = drape(faces, start, np.clip(hold[:, 0], 0, 1), body, frames)
    t = np.array([t for f in faces for t in ((f[0], f[1], f[2]), (f[0], f[2], f[3]))])
    settled = pk.relax(settled, t, 2, amount=0.35)
    # The base mesh has dense rings on the chest, which the cloth inherits as knots. Pockets lie there.
    settled = pk.relax(settled, t, 220, 1.0 - chest_front(c, w))
    # Folding moved the cloth sideways too. Let places follow the folded shape evenly, or seams and pockets wave.
    shift = pk.relax(c - settled / body.scale, t, 40)
    c = settled / body.scale + shift
    return Mesh(settled, t, c, w)


def bending(m: Mesh) -> Mesh:
    """Weights for cloth. It slides over the joints, so it bends over a much longer stretch than the skin does."""
    c, t, w = m.c, m.t, np.clip(m.w, 0, None)
    arm = arm_part(w)

    def give(a, b, share):
        moved = w[:, JOINT[a]] * share
        w[:, JOINT[a]] -= moved
        w[:, JOINT[b]] += moved

    # Trousers hang on the hips: not on the spine, and not from one thigh straight to the other.
    give("Spine", "Hips", smooth(2.0, 0.9, c[:, 1]))
    fork = smooth(1.5, 0.1, np.abs(c[:, 0])) * smooth(-3.0, -1.2, c[:, 1])
    give("ThighL", "Hips", fork)
    give("ThighR", "Hips", fork)
    w = pk.relax(w, t, 10)
    legs = smooth(-4.2, -2.6, c[:, 1]) * smooth(2.8, 1.6, c[:, 1]) * smooth(0.4, 0.1, arm)
    w = pk.relax(w, t, 90, 1.0 - legs)
    side = np.abs(c) * V(1, 0, 0) + c * V(0, 1, 1)
    pit = smooth(1.6, 0.8, np.linalg.norm(side - SHOULDER + V(0.1, 0.7, 0), axis=1))
    w = np.clip(pk.relax(w, t, 30, 1.0 - pit), 0, None)
    return Mesh(m.p, t, c, w / w.sum(1, keepdims=True))


def drape(faces, start, hold, body: Body, frames):
    pk.clear()
    scene = bpy.context.scene
    scene.gravity = (0, -9.81, 0)
    skin = [[i for i, _ in f] for f in body.base.faces["body"]]
    me = bpy.data.meshes.new("body")
    # Clothes bridge the chest and the seat instead of wrapping each form.
    c, t = body.base.v[:13380], np.array([t for f in skin for t in ((f[0], f[1], f[2]), (f[0], f[2], f[3]))])
    form = np.maximum(smooth(2.7, 3.2, c[:, 1]) * smooth(5.3, 4.8, c[:, 1]), smooth(-1.0, -0.6, c[:, 1]) * smooth(1.2, 0.8, c[:, 1]))
    form *= smooth(0.6, 0.2, arm_part(body.base.w[:13380]))
    me.from_pydata(pk.relax(body.straight[:13380], t, 60, 1.0 - form).tolist(), [], skin)
    solid = bpy.data.objects.new("body", me)
    scene.collection.objects.link(solid)
    solid.modifiers.new("hit", "COLLISION")
    solid.collision.thickness_outer = 0.004
    solid.collision.cloth_friction = 12.0
    me = bpy.data.meshes.new("cloth")
    me.from_pydata(start.tolist(), [], faces)
    ob = bpy.data.objects.new("cloth", me)
    scene.collection.objects.link(ob)
    g = ob.vertex_groups.new(name="hold")
    for i, k in enumerate(hold):
        if k > 0.01:
            g.add([i], float(k), "REPLACE")
    mod = ob.modifiers.new("cloth", "CLOTH")
    s = mod.settings
    s.quality, s.mass, s.air_damping = 6, 0.30, 3.0
    s.tension_stiffness = s.compression_stiffness = 18.0
    s.shear_stiffness, s.bending_stiffness = 6.0, 0.18
    s.shrink_min = -0.09  # More cloth than room: this is what makes the folds.
    s.vertex_group_mass, s.pin_stiffness = "hold", 1.0
    mod.collision_settings.distance_min = 0.004
    mod.collision_settings.collision_quality = 2
    mod.point_cache.frame_end = frames
    scene.frame_start, scene.frame_end = 1, frames
    for f in range(1, frames + 1):
        scene.frame_set(f)
    e = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
    co = np.empty(len(e.vertices) * 3, np.float32)
    e.vertices.foreach_get("co", co)
    return co.reshape(-1, 3).astype(float)
