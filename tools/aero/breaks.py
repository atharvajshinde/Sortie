#!/usr/bin/env python3
"""Works out where each jet breaks apart, and measures the pieces.

Usage: python3 tools/aero/breaks.py    (from the repository root)
Writes crates/sortie-core/src/breakup/table.rs. A jet has seven parts that can
break off: the outer wings, the tailplanes, the fins and the nose. Where the
cuts lie is a choice, given by the shares below; everything else is measured
on `<id>_high_lod1.glb`.
"""

import json
import struct

import numpy as np

from hulls import JETS, ROOT, SKIP, cut, triangles

OUT = ROOT / "crates/sortie-core/src/breakup/table.rs"
# Share of a wing, from the body to the tip, and of a fin, from the deck to its
# top, that stays on the jet.
WING_STAYS, FIN_STAYS = 0.40, 0.22
# The nose breaks this share of the way from the windscreen to its tip.
NOSE_STAYS = 0.18
# A piece meets the ground with this many points, at least this far apart, metres.
POINTS, APART = 8, 0.35


def spread(pts, count):
    """Points that stand out, each as far as it can be from those before."""
    mid = 0.5 * (pts.min(0) + pts.max(0))
    out = [pts[np.argmax(np.linalg.norm(pts - mid, axis=1))]]
    while len(out) < count:
        gaps = np.min([np.linalg.norm(pts - p, axis=1) for p in out], axis=0)
        if gaps.max() < APART:
            break
        out.append(pts[np.argmax(gaps)])
    return np.array(out)


def eye(jet):
    """The pilot's eye, which the model marks with an empty node."""
    raw = (ROOT / f"data/aircraft/{jet}/{jet}_high_lod1.glb").read_bytes()
    doc = json.loads(raw[20:20 + struct.unpack("<I", raw[12:16])[0]])
    x, y, z = next(n["translation"] for n in doc["nodes"] if n["name"] == "eye_point_cockpit")
    return np.array([z, -x, -y])


def ends(pts, axis):
    """The two ends of a cut along an axis."""
    return np.array([pts[np.argmin(pts[:, axis])], pts[np.argmax(pts[:, axis])]])


def parts_of(jet):
    half_body, deck = JETS[jet]
    nodes = triangles(ROOT / f"data/aircraft/{jet}/{jet}_high_lod1.glb")
    plain = {k: v for k, v in nodes.items() if not k.startswith(SKIP + ("stabilator", "canard"))}
    tris = np.concatenate(list(plain.values()))
    solid = np.concatenate([v for k, v in plain.items() if k != "canopy"])
    pts = tris.reshape(-1, 3)
    none = np.zeros((0, 3))

    wing = half_body + WING_STAYS * (np.abs(pts[:, 1]).max() - half_body)
    back = solid[solid[..., 0].max(1) < 0.5]
    # A flying wing has no fin that could break off.
    finned = -back[..., 2].min() > deck
    fin = deck + FIN_STAYS * max(-back[..., 2].min() - deck, 0)
    up = back.reshape(-1, 3)
    up = up[-up[:, 2] > fin]
    fin_front = up[:, 0].max() + 0.05 if finned else 0.0
    twin = finned and np.abs(up[:, 1]).min() > 0.3
    # The windows of a bomber are part of its body, just ahead of the eye.
    glass = nodes["canopy"][..., 0].max() if "canopy" in nodes else eye(jet)[0] + 1.0
    nose = glass + NOSE_STAYS * (pts[:, 0].max() - glass)

    out = []
    for side in (-1, 1):
        edge = cut(tris, 1, side * wing)
        out.append((np.concatenate([pts[side * pts[:, 1] > wing], edge]), ends(edge, 0)))
    for side in ("L", "R"):
        tail = nodes[f"stabilator_{side}"].reshape(-1, 3)
        # The root of the tailplane, where its spindle leaves the body.
        root = tail[np.abs(tail[:, 1]) < np.abs(tail[:, 1]).min() + 0.35]
        out.append((tail, ends(root, 0)))
    edge = cut(back, 2, -fin)
    for side in (-1, 1):
        if not finned:
            one, line = none, none
        elif twin:
            one, line = up[side * up[:, 1] > 0], edge[side * edge[:, 1] > 0]
        elif side < 0:
            one, line = up, edge
        else:
            one, line = none, none
        out.append((np.concatenate([one, line]), ends(line, 0) if len(line) else none))
    edge = cut(solid, 0, nose)
    out.append((np.concatenate([pts[pts[:, 0] > nose], edge]), np.concatenate([ends(edge, 1), ends(edge, 2)])))
    return (nose, wing, fin, fin_front), out


def main():
    row = lambda p: "[" + ", ".join(f"{x + 0.0:.2f}" for x in np.round(p, 2) + 0.0) + "]"
    text = [
        "// Written by tools/aero/breaks.py from the models. Change the script and run it again.",
        "",
        "use super::{Breaks, Shape};",
        "",
        "// Some measured lengths happen to be close to pi.",
        "#[allow(clippy::approx_constant)]",
        f"pub(super) static BREAKS: [Breaks; {len(JETS)}] = [",
    ]
    for jet in JETS:
        (nose, wing, fin, fin_front), parts = parts_of(jet)
        text += [
            "    Breaks {",
            f'        id: "{jet}",',
            f"        eye_m: {row(eye(jet))},",
            f"        nose_from_m: {nose:.2f},",
            f"        wing_from_m: {wing:.2f},",
            f"        fin_from_m: {fin:.2f},",
            f"        fin_front_m: {fin_front:.2f},",
            "        shapes: [",
        ]
        for pts, stub in parts:
            if not len(pts):
                text += ["            Shape::NONE,"]
                continue
            lo, hi = pts.min(0), pts.max(0)
            text += [
                "            Shape {",
                f"                middle_m: {row(0.5 * (lo + hi))},",
                f"                half_m: {row(np.maximum(0.5 * (hi - lo), 0.05))},",
                "                points_m: &[",
                *(f"                    {row(p)}," for p in spread(pts, POINTS)),
                "                ],",
                "                stub_m: &[",
                *(f"                    {row(p)}," for p in stub),
                "                ],",
                "            },",
            ]
        text += ["        ],", "    },"]
        print(jet, f"nose {nose:.2f} wing {wing:.2f} fin {fin:.2f} front {fin_front:.2f}", [len(p) for p, _ in parts])
    text += ["];", ""]
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_text("\n".join(text))
    print(f"wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
