#!/usr/bin/env python3
"""Pictures and frame costs of the airbase from fixed places a few metres away.

Usage: cargo build --release -p sortie-app
       python3 scripts/base_views.py [--tier potato|medium|high] [--software] [--bench]
                                     [--out DIR] [--size WxH] [VIEW...]

--software draws with Mesa llvmpipe, which needs no graphics chip. --bench prints
the timing summary of each view instead of taking a picture.
"""

import argparse
import math
import os
import re
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Eye in runway space (metres right of the runway, along it, above the ground),
# then where it looks: degrees right of the runway heading, and degrees up.
VIEWS = {
    # From the pilot's eye on the free stand, nose to the taxiway.
    "stand": ((183.0, -22.0, 3.0), -90, -4),
    "stand-left": ((183.0, -22.0, 3.0), 180, -6),
    "stand-right": ((183.0, -22.0, 3.0), 0, -6),
    # Standing beside a parked jet.
    "crew": ((172.0, -33.0, 1.7), 125, -4),
    "bottle": ((176.5, 25.5, 1.5), 50, -14),
    # Down the flight line, and into the open hangar.
    "line": ((170.0, -95.0, 2.2), 12, -3),
    "hangar": ((214.0, -120.0, 2.0), 90, 4),
    "shelter": ((212.0, -228.0, 2.0), 105, 4),
    "tower": ((214.0, 24.0, 2.0), 110, 14),
    "yard": ((286.0, -60.0, 2.2), 20, 0),
    "taxiway": ((125.0, -150.0, 3.0), 0, -4),
    "hold": ((92.0, 0.0, 3.0), -90, -6),
    # What stands on the base, from a few metres.
    "fuel": ((198.5, 24.0, 1.8), 62, -3),
    "tug": ((198.5, -33.5, 1.7), 48, -8),
    "loader": ((199.5, -7.5, 1.7), 45, -10),
    "gear": ((172.5, 14.5, 1.7), 105, -6),
    "trailers": ((199.5, -62.0, 1.7), 95, -10),
    "inside": ((236.0, -112.0, 2.0), 108, 6),
    "shelter-in": ((229.0, -235.0, 2.0), 90, 4),
    "cab": ((238.0, 10.5, 25.4), 90, -6),
    "park": ((369.0, 80.0, 2.2), -28, -3),
    "park-east": ((369.0, 96.0, 2.2), 55, -4),
    "gate": ((424.0, 74.5, 2.0), 97, 2),
    "post": ((213.0, -58.0, 1.8), 135, -4),
    "fire": ((286.0, 40.0, 2.0), 90, 2),
    "ops": ((292.0, -50.0, 1.8), 62, 6),
    "radar": ((412.0, 126.0, 2.2), 55, 8),
    "watch": ((424.0, -418.0, 2.0), 132, 10),
    "sign": ((112.0, -31.0, 1.7), -20, -5),
    "sign-hold": ((92.0, -14.0, 1.8), -118, -8),
    "ground": ((160.0, -20.0, 1.9), -60, -32),
    "turns": ((150.0, -22.0, 9.0), -75, -26),
    "lamp": ((216.0, -72.5, 2.0), 160, 48),
    # Whole base from low flight: must not change with close detail.
    "above": ((40.0, -420.0, 120.0), 25, -14),
}


def airfield():
    text = (ROOT / "data/terrain/sierra/terrain.ron").read_text()
    field = text[text.index("airfields:"):]
    return {k: float(re.search(rf"{k}: ([-\d.]+)", field)[1])
            for k in ("center_x_m", "center_z_m", "elevation_m", "heading_deg")}


def pose(view):
    (across, along, up), turn, pitch = VIEWS[view]
    af = airfield()
    h = math.radians(af["heading_deg"])
    x = af["center_x_m"] + across * math.cos(h) + along * math.sin(h)
    z = af["center_z_m"] + across * math.sin(h) - along * math.cos(h)
    heading = (af["heading_deg"] + turn) % 360
    return f"{x:.2f},{af['elevation_m'] + up:.2f},{z:.2f},{heading:.1f},{pitch}"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tier", default="high", choices=["potato", "medium", "high"])
    ap.add_argument("--software", action="store_true")
    ap.add_argument("--bench", action="store_true")
    ap.add_argument("--sky", default="morning", help="time of day, as the game's --sky takes it")
    ap.add_argument("--jobs", type=int, default=3, help="pictures taken at the same time")
    ap.add_argument("--frames", type=int, default=0)
    ap.add_argument("--out", type=Path, default=ROOT / "target/base")
    ap.add_argument("--size", default="1280x720")
    ap.add_argument("views", nargs="*", metavar="VIEW")
    args = ap.parse_args()
    unknown = set(args.views) - set(VIEWS)
    if unknown:
        ap.error(f"no such view: {', '.join(sorted(unknown))}; there are {', '.join(VIEWS)}")
    env = dict(os.environ, SDL_VIDEODRIVER="offscreen")
    if args.software:
        env["LIBGL_ALWAYS_SOFTWARE"] = "1"
    args.out.mkdir(parents=True, exist_ok=True)

    def shoot(view):
        picture = args.out / f"{view}-{args.tier}{'' if args.sky == 'morning' else '-' + args.sky}.png"
        cmd = [ROOT / "target/release/sortie", "--runway", "--free-fly", "--view", pose(view), "--tier", args.tier,
               "--size", args.size, "--sky", args.sky, "--weather", "clear", "--render-scale", "1", "--no-vsync"]
        if args.bench:
            cmd += ["--bench", "--frames", str(args.frames or (40 if args.software else 400))]
        else:
            cmd += ["--frames", str(args.frames or 12), "--screenshot", picture]
        run = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True)
        if run.returncode:
            raise RuntimeError(f"{view}: the game failed\n{run.stderr[-2000:]}")
        return f"== {view} {args.tier}\n{run.stdout.strip()}" if args.bench else str(picture)

    # Timings need the machine to themselves; pictures do not.
    with ThreadPoolExecutor(1 if args.bench else args.jobs) as pool:
        for line in pool.map(shoot, args.views or VIEWS):
            print(line, flush=True)


if __name__ == "__main__":
    main()
