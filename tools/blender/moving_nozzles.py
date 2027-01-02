"""Nozzles whose petals open and close, for the F-15C and the F/A-18C.

Each petal is a node of its own, hinged at the collar: `nozzle_petal_L_0` and so
on. It is exported at its narrowest, and `<node>_alt` holds the widest, as on
the F-16C. A jet with one engine (`single`) has one set, `nozzle_petal_0` and so on.
The collar stays the source's; its petals, one fixed cone, go.

The number of petals is that of the real engines: 15 on the F100, 12 on the
F404. The radii are estimates: the source's own cone lies between the narrow
and the wide end.
"""

import math

import numpy as np

import airframe_kit as ak
import f16c_external as fx
from f16c_external import MID, SIX, V, at, bx, frame_x, frame_z, lathe, log, merge, rot, sheet, tb

# Hinge (z in the source's frame, radius), the lip's radius when narrow and
# when wide, where the source's collar ends, and how far ahead of the lip the
# hot section may reach: farther in, a flat wall of the source's body closes the
# pipe (1.05 m in on the F-15C, 1.40 m on the F/A-18C) and would hide it.
SHAPES = {
    "f15c": dict(count=15, hinge=-7.80, root=0.553, narrow=0.33, wide=0.49, collar=-7.90, depth=1.02, links=True),
    "fa18c": dict(count=12, hinge=-7.40, root=0.420, narrow=0.27, wide=0.40, collar=-7.43, depth=1.36, links=False),
}
SEAL_LOD = (0.4, 0.0, 0.0)


def build(j, pieces):
    """Collar, hot section and petals on both sides."""
    m, s = j.m, SHAPES[j.name]
    c = j.d["nozzles"][0]
    o = j.at((c[0], c[1], 0))
    o = V(o[0], o[1], 0)
    hinge, lip = s["hinge"] - j.cg[2], c[2] - j.cg[2]
    across = at(o * V(-1, 1, 1)) @ at(-o)

    # The source closes its collar with discs; without them one sees inside.
    skin = pieces(1).p
    skin, _ = ak.carve(skin, [(V(0, 0, s["collar"] - j.cg[2]), V(0, 0, -1))])
    r = np.hypot(skin[..., 0] - o[0], skin[..., 1] - o[1])
    skin = skin[r.min(1) > 0.8 * s["root"]]
    collar = [m.skin("fuselage", ak.decimate(skin, 460), "petal", None, SIX, density=0.7, lod=(0.35, 0.12, 0.0), deg=50)]
    q = skin.reshape(-1, 3)
    end = q[q[:, 2] < q[:, 2].min() + 0.03]
    rim, z = float(np.median(np.hypot(end[:, 0] - o[0], end[:, 1] - o[1]))), float(end[:, 2].mean())
    collar.append(m.part("fuselage", lathe([(rim - 0.002, z + 0.04), (rim + 0.004, z + 0.01), (rim, z - 0.012), (rim - 0.012, z - 0.012), (rim - 0.014, z + 0.10)], 40, "steel", at(o)), 0.6, MID))

    # Hot section: behind the hinge the petals themselves are its wall. Rings
    # and turbine are only ever seen from behind, so that is the way they face.
    bore, deep = j.d["bore"], lip + s["depth"]
    inside = s["root"] - 0.022
    wall = lathe([(inside, hinge - 0.02), (inside - 0.03, hinge + 0.4 * (deep - hinge)), (bore, deep + 0.02)], 32, "liner", at(o))
    parts = [fx.inward(wall, o)]
    for k in (0.40, 0.74):
        parts.append(lathe([(bore * k - 0.018, deep - 0.21), (bore * k, deep - 0.16), (bore * k + 0.018, deep - 0.21)], 24, "burner", at(o)).flip())
    for a in np.linspace(0, 2 * math.pi, 8, endpoint=False):
        d = V(math.cos(a), math.sin(a), 0)
        parts.append(tb([o + V(0, 0, deep - 0.17) + d * bore * 0.25, o + V(0, 0, deep - 0.18) + d * bore], 0.010, 4, "burner", (False, False)))
    parts.append(lathe([(bore + 0.01, deep), (0.14, deep), (0.11, deep - 0.12), (0.0005, deep - 0.30)], 24, "turbine", at(o)).flip())
    collar.append(m.part("fuselage", merge(*parts), 0.45, MID))
    sides = (1,) if s.get("single") else (1, -1)
    for q in collar if len(sides) > 1 else ():
        m.copy(q, "fuselage", across)
    for sx in sides:
        j.shells.append((skin if sx > 0 else skin + across[:3, 3], ("petal",), 10))
    petals(j, s, V(o[0], o[1], hinge), hinge - lip, across)
    m.node("nozzle_exit_radii", "root", at(V(s["narrow"], s["wide"], 0)))


def petals(j, s, c, length, across):
    """One petal with the seals beside it, and its copies all round."""
    m, n = j.m, s["count"]
    r0, r1 = s["root"], s["narrow"]
    pitch = 2 * math.pi / n
    pivot = r0 - 0.012
    # The lip is `reach` from the hinge; its radius follows the petal's angle.
    reach = math.hypot(length, pivot - r1)
    narrow = math.asin((pivot - r1) / reach)
    opening = narrow - math.asin((pivot - s["wide"]) / reach)
    log(f"petals: {n} a side, {math.degrees(opening):.1f} degrees from {r1:.2f} to {s['wide']:.2f} m")
    half = 0.44 * pitch

    def shell(half0, half1, inset, rows, cols, mat, out, turn=0.0):
        grid = []
        for i in range(rows + 1):
            t = i / rows
            r = r0 + (r1 - r0) * t + 0.012 * math.sin(math.pi * t) - inset
            h = half0 + (half1 - half0) * t
            grid.append([c + V(r * math.sin(a + turn), r * math.cos(a + turn), -length * t) for a in np.linspace(-h, h, cols + 1)])
        return sheet(grid, mat, 50).facing((c + V(0, 0.4, -length / 2) + V(0, 5 if out else -5, 0)) * 1000)

    slope = V(0, math.sin(narrow), math.cos(narrow))
    on = lambda t, lift, x=0.0: c + V(x, r0 + (r1 - r0) * t + 0.012 * math.sin(math.pi * t) + lift, -length * t)  # noqa: E731
    tip = [[c + V(r * math.sin(a), r * math.cos(a), -length) for a in np.linspace(-half, half, 4)] for r in (r1, r1 - 0.012)]
    blade = merge(shell(half, half, 0.0, 4, 3, "petal", True), shell(half, half, 0.012, 2, 2, "petal_in", False),
                  sheet(tip, "petal_in").facing((c + V(0, 0.3, -5)) * 1000),
                  bx((0, 0, 0), (0.012, 0.014, length * 0.84), "petal", frame_z(on(0.49, 0.005), slope)))
    # Seals reach under both neighbours; each lies deeper than the one before,
    # or they would share a surface where they cross.
    seals = [shell(0.567 * pitch, 0.867 * pitch, 0.018 + 0.007 * k, 3, 4, "petal_in", False) for k in range(3 if n % 2 else 2)]
    strip = shell(0.15 * pitch, 0.25 * pitch, 0.014, 2, 1, "seal", True, pitch / 2)
    fine = []
    if s["links"]:
        # The F100 of the F-15 flies without covers over the rods that move it.
        fine = [tb([on(0.10, 0.030, x), on(0.62, 0.026, x * 0.5)], 0.008, 6, "petal_in") for x in (0.045, -0.045)]
        fine += [bx((0, 0, 0), (0.12 - 0.05 * t, 0.016, 0.022), "petal", frame_z(on(t, 0.008), slope), 0.003) for t in (0.10, 0.36, 0.64)]
    else:
        fine = [bx((0, 0, 0), (0.010, 0.010, length * 0.80), "petal", frame_z(on(0.48, 0.004, x), slope)) for x in (0.055, -0.055)]

    base = frame_x(c + V(0, pivot, 0), (1, 0, 0))
    lift = rot((1, 0, 0), opening, c + V(0, pivot, 0))
    made = {}

    def place(key, part, name, turn, density, lod, close=False):
        """The first one is painted; the others share its paint."""
        if key in made:
            m.copy(made[key][0], name, turn @ np.linalg.inv(made[key][1]))
            return
        m.close = close
        q = m.part(name, part, density, lod)
        m.close = False
        q.p, q.n = q.p @ turn[:3, :3].T + turn[:3, 3], q.n @ turn[:3, :3].T
        made[key] = (q, turn)

    sides = (("", np.eye(4)),) if s.get("single") else (("L_", np.eye(4)), ("R_", across))
    for side, shift in sides:
        for k in range(n):
            turn = shift @ at(c) @ rot((0, 0, 1), pitch * k) @ at(-c)
            name = f"nozzle_petal_{side}{k}"
            m.node(name, "root", turn @ base, alt=turn @ lift @ base)
            place("blade", blade, name, turn, 0.9, (0.5, 0.0, 0.0))
            deep = 2 if n % 2 and k == n - 1 else k % 2
            place(f"seal{deep}", seals[deep], name, turn, 0.6, SEAL_LOD)
            place("strip", strip, name, turn, 0.6, SEAL_LOD)
            place("fine", merge(*fine), name, turn, 0.9, SEAL_LOD, close=True)


def far_petals(m):
    """Every petal as one flat plate, for the two farthest models. They still
    move, and are wide enough to close the gaps that the seals fill nearer by.
    The material is drawn on both sides."""
    out = []
    for p in m.pieces:
        if not p.node.startswith("nozzle_petal_") or p.mat[0] != "petal" or p.close:
            continue
        # The outer face alone: its corners, seen from the hinge.
        inv = np.linalg.inv(m.nodes[p.node].bind)
        mine = p.mat == "petal"
        q = (p.p[mine] @ inv[:3, :3].T + inv[:3, 3]).reshape(-1, 3)
        n, uv = p.n[mine].reshape(-1, 3), p.uv[mine].reshape(-1, 2)
        first = 24 * 3
        q, n, uv = q[:first], n[:first], uv[:first]
        along = q[:, 2] if abs(q[:, 2]).max() > abs(q[:, 1]).max() else q[:, 1]
        far = along * np.sign(along[np.abs(along).argmax()])
        reach = far.max()
        pick = [int(np.argmax(sx * q[:, 0] + sz * 4 * far)) for sx, sz in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        assert len(set(pick)) == 4 and reach > 0.4, (p.node, pick, reach)
        world = p.p[mine].reshape(-1, 3)[:first]
        axis = m.nodes[p.node].bind[:3, 0]
        world = world + (q[:, :1] * np.where(far > reach / 2, 0.40, 0.12)[:, None]) * axis
        r = fx.thinned(p, 0)
        order = [pick[i] for i in (0, 1, 2, 0, 2, 3)]
        r.p, r.n, r.uv = (a[order].reshape(2, 3, -1) for a in (world, n, uv))
        # Wound like the face it stands for.
        if np.cross(r.p[0, 1] - r.p[0, 0], r.p[0, 2] - r.p[0, 0]) @ r.n[0].mean(0) < 0:
            r.p, r.n, r.uv = r.p[:, ::-1], r.n[:, ::-1], r.uv[:, ::-1]
        r.lod = (1.0, 1.0, 1.0)
        out.append(r)
    return out

