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
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/aircraft-gallery/liveries.jpg"
JETS = {"f16c": "F-16C", "f15c": "F-15C", "fa18c": "F/A-18C", "f22a": "F-22A", "f35a": "F-35A"}
LIVERIES = ("standard", "aggressor", "display", "leader", "black")
ROWS = (("high", "low-quarter"), ("high", "rear-quarter"), ("potato", "low-quarter"))
CELL = (480, 270)


def shoot(jet, livery, tier, view):
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(
            [ROOT / "target/release/sortie-tools", "jet-views", "--size", "960x540", "--tier", tier,
             "--aircraft", jet, "--livery", livery, "--out", tmp, f"clean:{view}"],
            cwd=ROOT, env=os.environ | {"SDL_VIDEODRIVER": "offscreen"}, check=True, timeout=300,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        picture = Image.open(next(Path(tmp).rglob("*.png"))).convert("RGB")
    return picture.resize(CELL, Image.Resampling.LANCZOS)


def main():
    width, height = CELL
    sheet = Image.new("RGB", (width * len(LIVERIES), height * len(JETS) * len(ROWS)))
    draw = ImageDraw.Draw(sheet)
    font = ImageFont.truetype(ROOT / "data/fonts/src/B612-Regular.ttf", 17)
    for j, (jet, name) in enumerate(JETS.items()):
        for r, (tier, view) in enumerate(ROWS):
            for c, livery in enumerate(LIVERIES):
                at = (c * width, (j * len(ROWS) + r) * height)
                sheet.paste(shoot(jet, livery, tier, view), at)
                draw.text((at[0] + 10, at[1] + 8), f"{name}, {livery}, {tier.capitalize()}", "white", font,
                          stroke_width=2, stroke_fill="black")
    sheet.save(OUT, quality=88)
    print(OUT)


if __name__ == "__main__":
    main()
