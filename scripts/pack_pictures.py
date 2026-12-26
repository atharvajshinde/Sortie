#!/usr/bin/env python3
"""The pictures on the Packs pages (D-930): one place without and with its pack.

  cargo build --release -p sortie-tools
  python3 scripts/pack_pictures.py FOLDER

FOLDER holds the two .sortiepack files of the release packs-1. Writes
data/pictures/<name>_without.png and <name>_with.png. The names belong to the
views in crates/sortie-app/src/packs.rs.
"""

import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "data/pictures"
TOOLS = ROOT / "target/release/sortie-tools"
# Height over width is PICTURE_SHAPE in crates/sortie-render/src/ui.rs.
SIZE = 960, 403
# Map, then sun (azimuth, elevation), then where the camera stands and looks.
VIEWS = {
    "nordland": ("230,32", {
        "pack_nordland_harbour": "3700,130,9700,5,-8",
        "pack_nordland_houses": "11250,150,10000,18,-9",
    }),
    "sierra": ("140,38", {
        "pack_sierra_town": "9300,1330,13300,310,-10",
        "pack_sierra_hills": "6200,1500,12800,265,-8",
        "pack_sierra_crest": "-8500,4000,15600,270,-3",
    }),
}


def shoot(job):
    terrain, pack = job
    sun, poses = VIEWS[terrain]
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(
            [TOOLS, "map-views", "--size", f"{2 * SIZE[0]}x{2 * SIZE[1]}", "--tier", "high", "--map", terrain,
             "--sun", sun, "--out", tmp, *(["--pack", pack] if pack else []),
             *(a for name, pose in poses.items() for a in ("--pose", f"{name}:{pose}"))],
            cwd=ROOT, env=os.environ | {"SDL_VIDEODRIVER": "offscreen", "LIBGL_ALWAYS_SOFTWARE": "1"},
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        for name in poses:
            picture = Image.open(next(Path(tmp).rglob(f"*{name}.png"))).convert("RGB")
            out = OUT / f"{name}_{'with' if pack else 'without'}.png"
            picture.resize(SIZE, Image.Resampling.LANCZOS).save(out, optimize=True)
            print(out.relative_to(ROOT), out.stat().st_size // 1000, "kB")


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    packs = {t: Path(sys.argv[1]).resolve() / f"hd-terrain-{t}.sortiepack" for t in VIEWS}
    for p in packs.values():
        if not p.is_file():
            sys.exit(f"{p} is missing")
    OUT.mkdir(exist_ok=True)
    with ThreadPoolExecutor(2) as pool:
        list(pool.map(shoot, [(t, p) for t, pack in packs.items() for p in (None, pack)]))


if __name__ == "__main__":
    main()
