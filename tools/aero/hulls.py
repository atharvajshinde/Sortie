#!/usr/bin/env python3
"""Measures the jets' models and writes them as a few boxes for collisions.

Usage: python3 tools/aero/hulls.py    (from the repository root)
Writes crates/sortie-sim/src/solids/hull_table.rs. The boxes come from cuts through
the model `<id>_high_lod1.glb`: the body in slices along its length, each wing
with the tail behind it in strips along the span, and the fins in two steps.
Landing gear, airbrakes and open doors are left out. The points that stand out
farthest are written too: they are what touches the ground first.
"""

import json
import struct
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "crates/sortie-sim/src/solids/hull_table.rs"
# Half width of the body with its intakes, and the height above which
# everything behind the cockpit is a fin. Read off the models, metres.
JETS = {
    "f16c": (1.0, 0.75),
    "f15c": (1.9, 0.95),
    "fa18c": (1.5, 0.75),
    "f22a": (2.1, 0.85),
    "f35a": (1.9, 0.8),
    "xf15": (1.9, 0.95),
    "tejas": (1.05, 1.0),
}
# Jets whose elevons are part of the wing: nothing of theirs counts as a tailplane.
TAILLESS = ("tejas",)
# The engine lies behind this place, metres; the one of the Tejas is long for so short a jet.
ENGINE_FROM = {"tejas": -1.5}
BODY_SLICES, WING_STRIPS, FIN_STEPS = 7, 5, 2
# Directions looked at for the points that stand out, and how close two may be, metres.
DIRECTIONS, APART = 160, 0.45
SKIP = ("gear", "airbrake", "tailhook", "bay_")


def node_matrix(n):
    if "matrix" in n:
        return np.array(n["matrix"]).reshape(4, 4).T
    x, y, z, w = n.get("rotation", [0, 0, 0, 1])
    turn = np.array([
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ])
    m = np.eye(4)
    m[:3, :3] = turn * np.array(n.get("scale", [1, 1, 1]))
    m[:3, 3] = n.get("translation", [0, 0, 0])
    return m


def triangles(path):
    """Triangles by node, in body axes: forward, right, down."""
    raw = path.read_bytes()
    size = struct.unpack("<I", raw[12:16])[0]
    doc, blob = json.loads(raw[20:20 + size]), raw[28 + size:]
    kinds = {5126: "<f4", 5123: "<u2", 5125: "<u4"}

    def read(k):
        a = doc["accessors"][k]
        view = doc["bufferViews"][a["bufferView"]]
        kind, n = np.dtype(kinds[a["componentType"]]), {"SCALAR": 1, "VEC3": 3}[a["type"]]
        at = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        step = view.get("byteStride", 0) or kind.itemsize * n
        return np.ndarray((a["count"], n), kind, blob, at, (step, kind.itemsize)).astype(float)

    out = {}

    def walk(i, above):
        n = doc["nodes"][i]
        m = above @ node_matrix(n)
        if "mesh" in n:
            for p in doc["meshes"][n["mesh"]]["primitives"]:
                v = read(p["attributes"]["POSITION"]) @ m[:3, :3].T + m[:3, 3]
                # glTF: x to the left, y up, z forward.
                v = np.stack([v[:, 2], -v[:, 0], -v[:, 1]], 1)
                out.setdefault(n["name"], []).append(v[read(p["indices"]).astype(int).reshape(-1, 3)])
        for c in n.get("children", []):
            walk(c, m)

    for r in doc["scenes"][0]["nodes"]:
        walk(r, np.eye(4))
    return {k: np.concatenate(v) for k, v in out.items()}


def cut(tris, axis, at):
    """Points where triangle edges cross the plane `axis` = `at`."""
    a, b = tris[:, [0, 1, 2]].reshape(-1, 3), tris[:, [1, 2, 0]].reshape(-1, 3)
    da, db = a[:, axis] - at, b[:, axis] - at
    hit = da * db < 0
    t = (da[hit] / (da[hit] - db[hit]))[:, None]
    return a[hit] + (b[hit] - a[hit]) * t


def boxes(jet):
    half_body, deck = JETS[jet]
    parts = triangles(ROOT / f"data/aircraft/{jet}/{jet}_high_lod1.glb")
    tail = np.concatenate([v for k, v in parts.items() if k.startswith("stabilator")])
    tris = np.concatenate([v for k, v in parts.items() if not k.startswith(SKIP)])
    pts = tris.reshape(-1, 3)
    tail_from = -99.0 if jet in TAILLESS else tail[..., 0].max()
    out = []

    def add(part, lo, hi):
        out.append((part, np.asarray(lo, float), np.asarray(hi, float)))

    # Body: everything near the middle; behind the cockpit only up to the deck.
    ends = np.linspace(pts[:, 0].min(), pts[:, 0].max(), BODY_SLICES + 1)
    for k, (x0, x1) in enumerate(zip(ends, ends[1:])):
        c = cut(tris, 0, 0.5 * (x0 + x1))
        c = c[np.abs(c[:, 1]) <= half_body + 0.3]
        if x1 < 1.0:
            c = c[c[:, 2] >= -deck]
        w = min(np.abs(c[:, 1]).max(), half_body)
        part = "Cockpit" if x0 > 1.0 else "Engine" if x1 < ENGINE_FROM.get(jet, -2.0) else "Fuselage"
        add(part, (x0, -w, c[:, 2].min()), (x1, w, c[:, 2].max()))
    # Wings and tail in strips, without the fins on them.
    tip = np.abs(pts[:, 1]).max()
    ends = np.linspace(half_body, tip, WING_STRIPS + 1)
    for y0, y1 in zip(ends, ends[1:]):
        for side, name in ((-1, "WingLeft"), (1, "WingRight")):
            c = cut(tris, 1, side * 0.5 * (y0 + y1))
            c = c[c[:, 2] >= -deck]
            y = sorted((side * y0, side * y1))
            add(name, (c[:, 0].min(), y[0], c[:, 2].min()), (c[:, 0].max(), y[1], c[:, 2].max()))
    # Fins: what stands above the deck behind the wing's middle.
    fins = tris[(tris[..., 0].max(1) < 0.5)]
    top = -fins[..., 2].min()
    ends = np.linspace(deck, top, FIN_STEPS + 1) if top > deck else []
    for h0, h1 in zip(ends, ends[1:]):
        c = cut(fins, 2, -0.5 * (h0 + h1))
        sides = [c[c[:, 1] < 0], c[c[:, 1] >= 0]] if np.abs(c[:, 1]).max() > 0.6 else [c]
        for s in sides:
            add("Fin", (s[:, 0].min(), s[:, 1].min(), -h1), (s[:, 0].max(), s[:, 1].max(), -h0))
    return tail_from, out, standing_out(pts, out)


def standing_out(pts, parts):
    """The farthest points of the jet in directions all round, with the part each belongs to."""
    k = np.arange(DIRECTIONS) + 0.5
    down, around = 1 - 2 * k / DIRECTIONS, k * np.pi * (1 + 5 ** 0.5)
    flat = np.sqrt(1 - down ** 2)
    ways = np.stack([flat * np.cos(around), flat * np.sin(around), down], 1)
    out = []
    for p in pts[np.argmax(pts @ ways.T, axis=0)]:
        if all(np.linalg.norm(p - q) > APART for _, q in out):
            gaps = [np.linalg.norm(np.maximum(np.maximum(lo - p, p - hi), 0)) for _, lo, hi in parts]
            out.append((parts[int(np.argmin(gaps))][0], p))
    return out


def main():
    text = [
        "// Written by tools/aero/hulls.py from the models. Change the script and run it again.",
        "",
        "use super::{Hull, HullBox, HullPoint};",
        "use crate::gun::HitPart::{Cockpit, Engine, Fin, Fuselage, WingLeft, WingRight};",
        "",
        "/// The jets, by the `id` in their data files.",
        "// Some measured lengths happen to be close to pi.",
        "#[allow(clippy::approx_constant)]",
        f"pub(super) static HULLS: [Hull; {len(JETS)}] = [",
    ]
    for jet in JETS:
        tail_from, parts, points = boxes(jet)
        text += ["    Hull {", f'        id: "{jet}",', f"        tail_from_m: {tail_from:.2f},", "        boxes: &["]
        for part, lo, hi in parts:
            mid, half = 0.5 * (lo + hi), 0.5 * (hi - lo)
            half = np.maximum(half, 0.05)
            show = lambda v: ", ".join(f"{x + 0.0:.2f}" for x in np.round(v, 2) + 0.0)
            text += [
                "            HullBox {",
                f"                part: {part},",
                f"                centre_m: [{show(mid)}],",
                f"                half_m: [{show(half)}],",
                "            },",
            ]
        text += ["        ],", "        points: &["]
        for part, p in points:
            text += [
                "            HullPoint {",
                f"                part: {part},",
                f"                at_m: [{', '.join(f'{x + 0.0:.2f}' for x in np.round(p, 2) + 0.0)}],",
                "            },",
            ]
        text += ["        ],", "    },"]
    text += ["];", ""]
    OUT.write_text("\n".join(text))
    print(f"wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
