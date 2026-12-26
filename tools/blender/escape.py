#!/usr/bin/env python3
"""Builds what an ejection shows up close: the pilot, the seat, the survival kit, the raft and the inflated life
preserver, into `data/escape/` (headless Blender 5.x, or `bpy` from PyPI with Python 3.13).

The body, its joints and weights are the CC0 MakeHuman base mesh (`fetch_assets.py`). The flight suit is dropped on it
by the cloth solver of `people_body.py`; the helmet and the seat are the downloaded models of `escape_models.py`;
everything else is in `escape_gear.py` and `escape_paint.py`. The files have
the format of `people.py`, so the game reads both with one loader. The seat, the kit and the raft have the same
skeleton with nothing in it, and their origin is told in `escape_gear.py`.

Usage:
  python3.13 tools/blender/escape.py --out-dir data/escape [--preview] [--again]
"""

from __future__ import annotations

import argparse
import pickle
import sys
import time
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import escape_gear as eg
import escape_paint as ep
import people as pe
import people_body as pb
import people_gear as pg
import people_kit as pk
import people_paint as pp

# The pipeline of `people.py` with other people, other paint and its own work directory.
pe.WORK = Path(__file__).resolve().parents[2] / "assets/prepared/escape"
pe.__file__ = __file__
pb.LOOKS = eg.LOOKS
pp.paint = ep.paint


def shape(k: int, again: bool) -> None:
    look = eg.LOOKS[k]
    nowhere = np.zeros((len(pk.JOINTS), 3))
    if look.name in ("Pilot", "Lobes"):
        base = pk.Base()
        body = pb.Body(base, eg.PILOT)
        joints = body.joints
        if look.name == "Lobes":
            pk.clear()
            parts = eg.lobes(body)
        else:
            f = pe.WORK / "pilot_cloth.npz"
            if again or not f.exists():
                m = pb.cloth(body)
                np.savez(f, p=m.p, t=m.t, c=m.c, w=m.w)
            z = np.load(f)
            pk.clear()
            parts = eg.pilot(base, body, pb.bending(pk.Mesh(z["p"], z["t"], z["c"], z["w"])))
    else:
        pk.clear()
        parts, joints = {"Seat": eg.seat, "Kit": eg.kit, "Raft": eg.raft}[look.name](), nowhere
    # The seat has open edges, at which thinning stops a little early.
    pg.BUDGET = tuple(int(n * (0.96 if look.name == "Seat" else 1.0)) for n in eg.BUDGET[look.name])
    (pe.WORK / f"{look.name}.pkl").write_bytes(pickle.dumps((pg.within_budget(parts), joints)))


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:]
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out-dir", type=Path)
    ap.add_argument("--preview", action="store_true", help="half-size pictures")
    ap.add_argument("--again", action="store_true", help="solve the cloth again")
    for name, n in (("--person", 1), ("--thin", 1), ("--paint", 2)):
        ap.add_argument(name, type=int, nargs=n, help=argparse.SUPPRESS)
    a = ap.parse_args(argv)
    pe.WORK.mkdir(parents=True, exist_ok=True)
    if a.person:
        return shape(a.person[0], a.again)
    if a.thin:
        return pe.thin_person(a.thin[0])
    if a.paint:
        return pe.paint_person(*a.paint)
    t0 = time.time()
    clock = lambda what: print(f"[escape] {what}: {time.time() - t0:.0f} s", flush=True)  # noqa: E731
    things = pe.all_people(a.again, list(range(len(eg.LOOKS))))
    clock("shaped")
    pe.pack(things, "CONVEX" if a.preview else "CONCAVE")
    clock("packed")
    levels = pe.levels_of_all(things)
    clock("thinned")
    meshes = {}
    for n in things:
        for lv in range(3):
            m = pk.join([m for m in levels[lv][n] if m is not None])
            assert len(m.t) <= eg.BUDGET[n][lv], (n, lv, len(m.t))
            meshes[f"{n}_lod{lv}"] = (n, m)
        print(f"[escape] {n}: {[len(meshes[f'{n}_lod{lv}'][1].t) for lv in range(3)]} triangles", flush=True)
    a.out_dir.mkdir(parents=True, exist_ok=True)
    pk.write_glb(a.out_dir / "people.glb", meshes, {n: j for n, (_, j) in things.items()}, {})
    colour, detail, _ = pe.pictures(things, pe.HIGH_PX // (2 if a.preview else 1))
    clock("painted")
    pe.save(a.out_dir / "people_high.png", colour)
    pe.save(a.out_dir / "people_high_detail.png", detail)
    pe.save(a.out_dir / "people_potato.png", pe.potato_picture(colour, detail))
    clock("done")


if __name__ == "__main__":
    main()
