#!/usr/bin/env python3
"""Real buildings for the free packs (D-858), as one box each.

  python3 scripts/hd/fetch_houses.py sierra|nordland

Sierra: USA Structures (FEMA, Oak Ridge National Laboratory, USGS), CC BY 4.0.
Nordland: N50 Kartdata, ©Kartverket, CC BY 4.0, from the archives that
scripts/fetch_ways.py keeps in .cache/ways/. Both give outlines without
heights, so the height of the walls is an estimate from size and use.
Writes .cache/hd/<map>/houses.npy: east and south of the whole map's
north-west corner, long side, short side, yaw, height; metres and radians.
"""

import re
import sys
import zipfile
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
LAYER = "https://services2.arcgis.com/FiaPA4ga0iQKduv3/ArcGIS/rest/services/USA_Structures_View/FeatureServer/0/query"
CORNER = {"sierra": (314_560.0, 4_146_400.0), "nordland": (388_080.0, 7_554_920.0)}
CORE = 61_440.0, 102_400.0
# N50 building types that are high halls or blocks; the first figures of the
# Norwegian table of building types.
HALLS = ("21", "22", "23", "24", "31", "33", "43", "44", "65", "67", "71")


def box(ring):
    """The smallest rectangle round an outline: middle, sides, direction."""
    p = np.asarray(ring, float)
    best = None
    for d in np.diff(p, axis=0):
        length = np.hypot(*d)
        if length < 0.5:
            continue
        u = d / length
        v = np.array([-u[1], u[0]])
        a, b = p @ u, p @ v
        w, h = np.ptp(a), np.ptp(b)
        if best is None or w * h < best[0]:
            best = w * h, u * (a.min() + a.max()) / 2 + v * (b.min() + b.max()) / 2, w, h, u
    if best is None:
        return None
    _, mid, w, h, u = best
    if h > w:
        w, h, u = h, w, np.array([-u[1], u[0]])
    # An angled outline fills only a part of its box.
    x, y = p[:, 0] - p[0, 0], p[:, 1] - p[0, 1]
    area = abs(np.sum(x[:-1] * y[1:] - x[1:] * y[:-1])) / 2
    share = np.clip(area / max(w * h, 1.0), 0.4, 1.0)
    # South is positive in the game.
    return mid, w * share**0.5, h * share**0.5, np.arctan2(-u[1], u[0]) % np.pi


def sierra():
    import requests

    out, start = [], 0
    while True:
        r = requests.get(LAYER, headers={"User-Agent": "terrain-fetch/1.0"}, timeout=60, params={
            "where": "1=1", "geometry": "376000,4044000,416960,4084960", "geometryType": "esriGeometryEnvelope",
            "inSR": 26911, "outSR": 26911, "outFields": "OBJECTID,OCC_CLS", "orderByFields": "OBJECTID",
            "resultOffset": start, "resultRecordCount": 1000, "f": "json"})
        r.raise_for_status()
        rows = r.json()["features"]
        for f in rows:
            b = box(f["geometry"]["rings"][0])
            if b:
                home = f["attributes"]["OCC_CLS"] in ("Residential", "Unclassified")
                area = b[1] * b[2]
                out.append((b, 3.0 if home and area < 400 else 4.2 if area < 1200 else 6.0))
        if len(rows) < 1000:
            return out
        start += 1000


def nordland():
    out = []
    for path in sorted((ROOT / ".cache/ways").glob("n50_*.zip")):
        z = zipfile.ZipFile(path)
        name = next(n for n in z.namelist() if "BygningerOgAnlegg" in n)
        for part in re.findall(r"<app:Bygning .*?</app:Bygning>", z.read(name).decode(), re.S):
            kind = (re.search(r"<app:bygningstype>(\d+)", part) or ["", "999"])[1]
            ring = re.search(r"<gml:posList>([^<]+)", part)
            spot = re.search(r"<gml:pos>([^<]+)", part)
            if ring:
                p = np.array(ring[1].split(), float).reshape(-1, 2)
                b = box(p)
            elif spot:
                p = np.array(spot[1].split(), float)
                # Only a point: a house of common size, turned some way.
                turn = (int(p[0]) * 7 + int(p[1]) * 13) % 12 * np.pi / 12
                b = p, *((8.0, 6.0) if kind[:2] in ("16", "18", "24") else (11.5, 8.5)), turn
            else:
                continue
            if b:
                high = 7.0 if kind[:2] in HALLS else 5.2 if b[1] * b[2] < 300 else 8.0
                out.append((b, 3.0 if b[1] * b[2] < 60 else high))
    return out


def main():
    name = sys.argv[1]
    west, north = CORNER[name]
    rows = [(m[0] - west, north - m[1], w, h, yaw, tall)
            for (m, w, h, yaw), tall in {"sierra": sierra, "nordland": nordland}[name]()]
    a = np.array(rows, np.float32)
    lo, hi = CORE
    a = a[((a[:, :2] > lo + 20) & (a[:, :2] < hi - 20)).all(1) & (a[:, 3] > 2.5)]
    out = ROOT / ".cache/hd" / name / "houses.npy"
    out.parent.mkdir(parents=True, exist_ok=True)
    np.save(out, a)
    print(f"{len(a)} buildings, sides {np.median(a[:, 2]):.1f} x {np.median(a[:, 3]):.1f} m (median), largest {a[:, 2].max():.0f} m")


if __name__ == "__main__":
    main()
