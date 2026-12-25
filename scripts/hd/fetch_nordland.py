#!/usr/bin/env python3
"""Raw heights for the pack "HD Terrain: Nordland" (D-858).

  python3 scripts/hd/fetch_nordland.py heights|outer_heights

NHM terrain model, coverage nhm_dtm_topo_25833: (C)Kartverket, CC BY 4.0
(https://creativecommons.org/licenses/by/4.0/), at 2.5 m in the core and at
20 m outside. The server answers from a copy with 10 m between samples as soon
as pixels are larger than about 2 m, so the core is asked for at 1.25 m and
averaged here. There is no finer free colour of this country than the
map already has, so the pack has none.
Results go to .cache/hd/nordland/. A step that was cut off goes on where it was.
"""

import sys
from pathlib import Path

import numpy as np

# The scripts of the map itself come first: one has the name of this file.
sys.path[:0] = [str(Path(__file__).resolve().parents[k]) for k in (1, 0)]
from fetch_nordland import WCS, Tiff  # noqa: E402

import fetch_sierra as fs  # noqa: E402
from cog import get  # noqa: E402

OUT = Path(".cache/hd/nordland")
# West, north, spacing, cells, pixels asked for per sample along each side.
CORE = (449_520.0, 7_493_480.0, 2.5, 16384, 2)
OUTER = (388_080.0, 7_554_920.0, 20.0, 8192, 1)


def heights(name, west, north, step, cells, finer):
    n = cells + 1 + 2 * fs.PAD
    a = fs.grid(name, n)
    done_dir = OUT / f"{name}.done"
    done_dir.mkdir(exist_ok=True)
    block = 1024

    def fill(at):
        mark = done_dir / f"{at[0]}_{at[1]}"
        if mark.exists():
            return
        j1, i1 = min(at[0] + block, n), min(at[1] + block, n)
        # Pixels are areas there and points here: half a step further out.
        x0, x1 = ((i - fs.PAD - 0.5) * step + west for i in (at[1], i1))
        y0, y1 = (north - (j - fs.PAD - 0.5) * step for j in (at[0], j1))
        data = get(WCS, params={
            "service": "WCS", "version": "1.0.0", "request": "GetCoverage",
            "coverage": "nhm_dtm_topo_25833", "crs": "EPSG:25833",
            "bbox": f"{x0},{y1},{x1},{y0}", "width": (i1 - at[1]) * finer, "height": (j1 - at[0]) * finer,
            "format": "GeoTIFF"})  # fmt: skip
        if data[:4] != b"II*\0":
            raise OSError(f"{at}: no picture: {data[:200]!r}")
        v = Tiff(data).image(np.nan)
        v = np.where((v > -100) & (v < 2500), v, np.nan)
        # A sample with sea in it counts as sea.
        v = v.reshape(j1 - at[0], finer, i1 - at[1], finer).mean((1, 3))
        a[at[0] : j1, at[1] : i1] = v
        mark.touch()

    fs.run(fill, [(j, i) for j in range(0, n, block) for i in range(0, n, block)], 5)
    a.flush()
    s = a[::7, ::7]
    print(f"{name}: {np.isnan(s).mean() * 100:.2f}% empty (sea), {np.nanmin(s):.1f} to {np.nanmax(s):.0f} m")


STEPS = {"heights": ("height_core", *CORE), "outer_heights": ("height_outer", *OUTER)}

if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] not in STEPS:
        sys.exit(__doc__)
    OUT.mkdir(parents=True, exist_ok=True)
    fs.OUT = OUT
    heights(*STEPS[sys.argv[1]])
