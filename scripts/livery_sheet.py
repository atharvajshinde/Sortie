#!/usr/bin/env python3
"""Draws every jet in every livery into docs/aircraft-gallery/liveries.jpg.

Usage: cargo build --release -p sortie-tools
       python3 scripts/livery_sheet.py

Needs Pillow. One column for each livery. Every jet has three rows: from the
front and from behind on High, and from the front on Potato.
"""

import os
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/aircraft-gallery/liveries.jpg"
JETS = {"f16c": "F-16C", "f15c": "F-15C", "fa18c": "F/A-18C", "f22a": "F-22A", "f35a": "F-35A", "tejas": "Tejas"}
LIVERIES = ("standard", "aggressor", "display", "leader", "black")
ROWS = (("high", "quarter"), ("high", "rear-quarter"), ("potato", "quarter"))
CELL = (480, 270)


def shoot(job):
    """Every livery of one jet in one tier: {(jet, tier, view, livery): picture}."""
    jet, tier = job
    views = [view for t, view in ROWS if t == tier]
    liveries = [word for livery in LIVERIES for word in ("--livery", livery)]
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(
            [ROOT / "target/release/sortie-tools", "jet-views", "--size", "960x540", "--tier", tier, "--aircraft", jet,
             *liveries, "--out", tmp, *(f"clean:{view}" for view in views)],
            cwd=ROOT, env=os.environ | {"SDL_VIDEODRIVER": "offscreen"}, check=True, timeout=300,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        return {
            (jet, tier, view, livery): Image.open(Path(tmp, livery, f"clean-{view}.png")).convert("RGB")
            .resize(CELL, Image.Resampling.LANCZOS)
            for view in views for livery in LIVERIES
        }


def main():
    width, height = CELL
    pictures = {}
    with ThreadPoolExecutor(3) as pool:
        for part in pool.map(shoot, [(jet, tier) for jet in JETS for tier in ("high", "potato")]):
            pictures |= part
    cells = [(jet, tier, view, livery) for jet in JETS for tier, view in ROWS for livery in LIVERIES]
    sheet = Image.new("RGB", (width * len(LIVERIES), height * len(cells) // len(LIVERIES)))
    draw = ImageDraw.Draw(sheet)
    font = ImageFont.truetype(ROOT / "data/fonts/src/B612-Regular.ttf", 17)
    for i, cell in enumerate(cells):
        jet, tier, _, livery = cell
        x, y = i % len(LIVERIES) * width, i // len(LIVERIES) * height
        sheet.paste(pictures[cell], (x, y))
        draw.text((x + 10, y + 8), f"{JETS[jet]}, {livery}, {tier.capitalize()}", "white", font,
                  stroke_width=2, stroke_fill="black")
    sheet.save(OUT, quality=88)
    print(OUT)


if __name__ == "__main__":
    main()
