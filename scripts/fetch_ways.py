#!/usr/bin/env python3
"""Roads and streams of the core of a map.

  python3 scripts/fetch_ways.py sierra nordland himalayas

Writes data/terrain/<map>/ways.png, 2048 x 2048 texels of 20 m, RGBA:
  R, G  way to the nearest road or stream, east and south, 128 = here,
        1 step = 0.5 m, so that a line stays sharp between texels;
  B     what it is: 0 nothing near, 60 stream, 120 track, 140 railway,
        180 road, 240 highway;
  A     its half width, 1 step = 0.1 m.

Sources, all free to share:
  Sierra    roads: US Census Bureau, TIGER/Line 2023 (public domain);
            streams: USGS National Hydrography Dataset (public domain).
  Nordland  roads and streams: N50 Kartdata, (c) Kartverket, CC BY 4.0.
  Himalayas roads, railway and streams: (c) OpenStreetMap contributors, ODbL
            1.0. That file alone is under the ODbL as well.
Raw files are kept in .cache/ways/. Needs numpy, Pillow and requests.
"""

import io
import json
import math
import re
import struct
import sys
import time
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

import numpy as np
import requests
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / ".cache" / "ways"
AGENT = {"User-Agent": "terrain-fetch/1.0"}
SIZE, CELL, REACH = 2048, 20.0, 63.0
STREAM, TRACK, RAIL, ROAD, HIGHWAY = 60, 120, 140, 180, 240

MAPS = {
    # West and north edge of the core in its projection.
    "sierra": (376_000.0, 4_084_960.0),
    "nordland": (449_520.0, 7_493_480.0),
    "himalayas": (468_669.0, 3_786_234.0),
}


def fetched(name, url, **kw):
    path = CACHE / name
    if not path.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        for k in range(5):
            r = requests.get(url, headers=AGENT, timeout=180, **kw)
            if r.ok:
                break
            time.sleep(4 * (k + 1))
        r.raise_for_status()
        path.write_bytes(r.content)
    return path.read_bytes()


def utm(lon, lat, middle):
    """Metres east and north on GRS80 (Krueger's series)."""
    a, f = 6378137.0, 1 / 298.257222101
    n = f / (2 - f)
    big = a / (1 + n) * (1 + n**2 / 4 + n**4 / 64)
    al = [n / 2 - 2 * n**2 / 3 + 5 * n**3 / 16, 13 * n**2 / 48 - 3 * n**3 / 5, 61 * n**3 / 240]
    p, l = np.radians(lat), np.radians(lon - middle)
    e = 2 * math.sqrt(n) / (1 + n)
    t = np.sinh(np.arctanh(np.sin(p)) - e * np.arctanh(e * np.sin(p)))
    x, y = np.arctan2(t, np.cos(l)), np.arctanh(np.sin(l) / np.sqrt(1 + t * t))
    east = y + sum(c * np.cos(2 * (j + 1) * x) * np.sinh(2 * (j + 1) * y) for j, c in enumerate(al))
    north = x + sum(c * np.sin(2 * (j + 1) * x) * np.cosh(2 * (j + 1) * y) for j, c in enumerate(al))
    return 500_000 + 0.9996 * big * east, 0.9996 * big * north


def shapes(shp, dbf):
    """Lines of a shapefile with their attributes."""
    count, head, step = struct.unpack("<xxxxIHH", dbf[:12])
    fields, o, at = {}, 32, 1
    while dbf[o] != 0x0D:
        fields[dbf[o : o + 11].split(b"\0")[0].decode()] = (at, dbf[o + 16])
        at += dbf[o + 16]
        o += 32
    o, k = 100, 0
    while o < len(shp):
        length = struct.unpack(">i", shp[o + 4 : o + 8])[0] * 2
        body = shp[o + 8 : o + 8 + length]
        row = dbf[head + k * step : head + (k + 1) * step]
        o, k = o + 8 + length, k + 1
        if struct.unpack("<i", body[:4])[0] not in (3, 13, 23):
            continue
        parts, points = struct.unpack("<ii", body[36:44])
        starts = list(struct.unpack(f"<{parts}i", body[44 : 44 + 4 * parts])) + [points]
        xy = np.frombuffer(body, "<f8", points * 2, 44 + 4 * parts).reshape(-1, 2)
        info = {n: row[a : a + w].decode("latin1").strip() for n, (a, w) in fields.items()}
        for a, b in zip(starts, starts[1:]):
            yield xy[a:b], info


def sierra(box):
    kinds = {"S1100": (HIGHWAY, 5.5), "S1200": (HIGHWAY, 5.0), "S1400": (ROAD, 3.2), "S1630": (ROAD, 3.2),
             "S1640": (ROAD, 3.0), "S1500": (TRACK, 1.7), "S1740": (TRACK, 2.0)}
    # Inyo, Fresno, Tulare.
    for county in ("06027", "06019", "06107"):
        name = f"tl_2023_{county}_roads"
        z = zipfile.ZipFile(io.BytesIO(fetched(name + ".zip", f"https://www2.census.gov/geo/tiger/TIGER2023/ROADS/{name}.zip")))
        for xy, info in shapes(z.read(name + ".shp"), z.read(name + ".dbf")):
            if info["MTFCC"] in kinds:
                e, n = utm(xy[:, 0], xy[:, 1], -117.0)
                yield np.column_stack([e, n]), *kinds[info["MTFCC"]]
    url = "https://hydro.nationalmap.gov/arcgis/rest/services/nhd/MapServer/6/query"
    step = 10_240
    for j in range(4):
        for i in range(4):
            b = (box[0] + i * step, box[1] + j * step, box[0] + (i + 1) * step, box[1] + (j + 1) * step)
            offset = 0
            while True:
                q = {"where": "1=1", "geometry": ",".join(map(str, b)), "geometryType": "esriGeometryEnvelope",
                     "inSR": 26911, "outSR": 26911, "outFields": "ftype,fcode", "f": "json",
                     "resultOffset": offset, "resultRecordCount": 1000}
                r = json.loads(fetched(f"nhd_{i}_{j}_{offset}.json", url, params=q))
                rows = r.get("features", [])
                for f in rows:
                    a = {k.lower(): v for k, v in f["attributes"].items()}
                    # 46006 flows all year, 46003 part of it, 336.. canals.
                    wide = {46006: 2.6, 46003: 1.4, 46000: 1.4}.get(a["fcode"], 2.4 if a["ftype"] == 336 else 0)
                    if wide:
                        for path in f["geometry"]["paths"]:
                            yield np.asarray(path)[:, :2], STREAM, wide
                if len(rows) < 1000 and not r.get("exceededTransferLimit"):
                    break
                offset += len(rows)


def n50():
    """N50 of the municipalities of the core, as GML."""
    out = []
    for code, name in (("1804", "Bodø"), ("1838", "Gildeskål"), ("1839", "Beiarn")):
        path = CACHE / f"n50_{code}.zip"
        if not path.exists():
            CACHE.mkdir(parents=True, exist_ok=True)
            order = {"orderLines": [{
                "metadataUuid": "ea192681-d039-42ec-b1bc-f3ce04c189ac",
                "areas": [{"code": code, "type": "kommune", "name": name}],
                "projections": [{"code": "25833", "name": "EUREF89 UTM sone 33, 2d", "codespace": "http://www.opengis.net/def/crs/EPSG/0/25833"}],
                "formats": [{"name": "GML"}],
            }]}
            r = requests.post("https://nedlasting.geonorge.no/api/order", json=order, headers=AGENT, timeout=180)
            r.raise_for_status()
            url = r.json()["files"][0]["downloadUrl"]
            got = requests.get(url, headers=AGENT, timeout=600)
            got.raise_for_status()
            path.write_bytes(got.content)
        out.append(zipfile.ZipFile(path))
    return out


def gml_lines(member):
    """(kind, attributes, points) of every feature with a line in it."""
    for _, el in ET.iterparse(member):
        if not el.tag.endswith("featureMember") and not el.tag.endswith("}member"):
            continue
        for f in el:
            info = {c.tag.split("}")[1]: (c.text or "").strip() for c in f.iter() if len(c) == 0}
            for pos in f.iter():
                if pos.tag.endswith("posList") and pos.text:
                    dim = int(pos.get("srsDimension") or 2)
                    v = np.array(pos.text.split(), np.float64)
                    if len(v) % dim == 0:
                        yield f.tag.split("}")[1], info, v.reshape(-1, dim)[:, :2]
        el.clear()


def nordland(_box):
    for z in n50():
        for name in z.namelist():
            if not name.endswith(".gml") or not re.search("Samferdsel|Arealdekke", name):
                continue
            for kind, info, xy in gml_lines(z.open(name)):
                if kind in ("VegSenterlinje", "Veglenke"):
                    k = info.get("vegkategori", "")
                    big = k in ("E", "R", "F")
                    yield xy, HIGHWAY if big else ROAD, 3.6 if big else 2.4
                elif kind == "Sti" or kind == "Traktorveg" or "raktorveg" in " ".join(info.values()):
                    yield xy, TRACK, 1.5 if kind != "Sti" else 0.6
                elif kind in ("Elv", "ElvBekk", "ElveBekk", "Bekk", "ElvBekkMidtlinje"):
                    yield xy, STREAM, 1.8


def overpass(box):
    """OpenStreetMap's lines round the Himalayan core, with their points."""
    s, w, n, e = 33.83, 74.65, 34.215, 75.115
    ask = (f"[out:json][timeout:170];(way[highway]({s},{w},{n},{e});way[railway=rail]({s},{w},{n},{e});"
           f"way[waterway]({s},{w},{n},{e}););out geom;")
    raw = fetched("osm_himalayas.json", "https://overpass-api.de/api/interpreter", params={"data": ask})
    for el in json.loads(raw)["elements"]:
        p = np.array([(g["lon"], g["lat"]) for g in el.get("geometry", [])], float)
        if len(p) > 1:
            yield np.column_stack(utm(p[:, 0], p[:, 1], 75.0)), el.get("tags", {})


HIGHWAYS = {
    "motorway": (HIGHWAY, 7.0), "trunk": (HIGHWAY, 6.0), "primary": (HIGHWAY, 4.6), "secondary": (ROAD, 3.8),
    "tertiary": (ROAD, 3.2), "unclassified": (ROAD, 2.5), "residential": (ROAD, 2.2), "living_street": (ROAD, 2.2),
    "service": (ROAD, 2.0), "construction": (TRACK, 3.0), "track": (TRACK, 1.5), "path": (TRACK, 0.6),
    "footway": (TRACK, 0.6),
}


def himalayas(box):
    for xy, tags in overpass(box):
        road = tags.get("highway", "").removesuffix("_link")
        if road in HIGHWAYS:
            yield xy, *HIGHWAYS[road]
        elif "railway" in tags:
            yield xy, RAIL, 2.6
        elif tags.get("waterway") in ("stream", "river", "canal", "drain", "ditch"):
            yield xy, STREAM, {"river": 5.0, "canal": 3.5, "stream": 2.0}.get(tags["waterway"], 1.3)


def runways(folder):
    """Middle, direction and half length of the airfields, x east, z south."""
    text = (folder / "terrain.ron").read_text()
    for m in re.finditer(r"center_x_m: ([-\d.]+),\s*center_z_m: ([-\d.]+).*?heading_deg: ([\d.]+),.*?length_m: ([\d.]+)", text, re.S):
        x, z, h, l = map(float, m.groups())
        yield x, z, math.radians(h), l / 2


def bake(name):
    west, north = MAPS[name]
    half = SIZE * CELL / 2
    box = (west, north - 2 * half, west + 2 * half, north)
    folder = ROOT / "data" / "terrain" / name
    best = np.full((SIZE, SIZE), np.inf, np.float32)
    dx, dz = np.zeros((2, SIZE, SIZE), np.float32)
    kind, wide = np.zeros((2, SIZE, SIZE), np.uint8)
    lines = list({"sierra": sierra, "nordland": nordland, "himalayas": himalayas}[name](box))
    # Roads last: they lie over streams.
    lines.sort(key=lambda l: l[1])
    metres = {}
    for xy, what, half_w in lines:
        x, z = xy[:, 0] - west, north - xy[:, 1]
        for ax, az, bx, bz in zip(x, z, x[1:], z[1:]):
            i0, i1 = int((min(ax, bx) - REACH) / CELL), int((max(ax, bx) + REACH) / CELL) + 1
            j0, j1 = int((min(az, bz) - REACH) / CELL), int((max(az, bz) + REACH) / CELL) + 1
            i0, j0, i1, j1 = max(i0, 0), max(j0, 0), min(i1, SIZE), min(j1, SIZE)
            if i0 >= i1 or j0 >= j1:
                continue
            px = (np.arange(i0, i1) + 0.5) * CELL
            pz = ((np.arange(j0, j1) + 0.5) * CELL)[:, None]
            ux, uz = bx - ax, bz - az
            l2 = ux * ux + uz * uz
            metres[what] = metres.get(what, 0) + math.sqrt(l2)
            t = np.clip(((px - ax) * ux + (pz - az) * uz) / max(l2, 1e-6), 0, 1)
            ox, oz = ax + t * ux - px, az + t * uz - pz
            d = np.hypot(ox, oz)
            # A road within a texel and a half hides a stream.
            d = np.where(d < REACH, d - (0.12 * what if what > STREAM else 0), np.inf)
            s = np.s_[j0:j1, i0:i1]
            near = d < best[s]
            best[s] = np.where(near, d, best[s])
            dx[s], dz[s] = np.where(near, ox, dx[s]), np.where(near, oz, dz[s])
            kind[s] = np.where(near, what, kind[s])
            wide[s] = np.where(near, round(half_w * 10), wide[s])
    # None over the airfields, whose own ground is drawn, nor on water.
    px = (np.arange(SIZE) + 0.5) * CELL - half
    for x, z, h, length in runways(folder):
        along = (px - x) * math.sin(h) - (px[:, None] - z) * math.cos(h)
        across = (px - x) * math.cos(h) + (px[:, None] - z) * math.sin(h)
        kind[(np.abs(along) < length + 420) & (across > -160) & (across < 760)] = 0
    lu = np.asarray(Image.open(folder / "albedo.png").getchannel("A").resize((SIZE, SIZE), Image.BOX))
    kind[lu < 12] = 0
    gone = kind == 0
    byte = lambda v: np.where(gone, 255, np.clip(np.round(v * 2) + 128, 0, 255)).astype(np.uint8)
    out = np.dstack([byte(dx), byte(dz), kind, np.where(gone, 0, wide)])
    Image.fromarray(out.astype(np.uint8)).save(folder / "ways.png", compress_level=9)
    print(name, {k: f"{v / 1000:.0f} km" for k, v in metres.items()}, f"{(folder / 'ways.png').stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    if not sys.argv[1:] or any(m not in MAPS for m in sys.argv[1:]):
        sys.exit(__doc__)
    for m in sys.argv[1:]:
        bake(m)
