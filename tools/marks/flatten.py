#!/usr/bin/env python3
"""Rewrites the three marks of the opening card so the game can read them.

The game's path reader (crates/sortie-render/src/logo.rs) knows only absolute
M, L, C and Z. The outlines stay as published; only the notation changes.

Usage: tools/marks/flatten.py   (needs fonttools and a network connection)
"""

import re
import urllib.request
from pathlib import Path

from fontTools.pens.transformPen import TransformPen
from fontTools.svgLib.path import parse_path

from pen import PathPen

ICONS = "https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/"
SOURCES = {
    "github": ICONS + "github.svg",
    "open_source": ICONS + "opensourceinitiative.svg",
    "rust": "https://raw.githubusercontent.com/rust-lang/rust-artwork/master/logo/rust-logo-single-path.svg",
}
OUT = Path(__file__).resolve().parents[2] / "data" / "marks"
SIZE = 100.0


def flatten(svg):
    _, _, w, h = map(float, re.search(r'viewBox="([^"]+)"', svg)[1].split())
    move = re.search(r'transform="translate\(([^)]+)\)"', svg)
    dx, dy = map(float, move[1].split(",")) if move else (0.0, 0.0)
    (d,) = re.findall(r'\sd="([^"]+)"', svg)
    k = SIZE / max(w, h)
    pen = PathPen()
    parse_path(d, TransformPen(pen, (k, 0, 0, k, dx * k, dy * k)))
    return pen.data()


for name, url in SOURCES.items():
    with urllib.request.urlopen(url, timeout=30) as reply:
        path = flatten(reply.read().decode())
    (OUT / f"{name}.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path d="{path}"/></svg>\n'
    )
    print(name, len(path))
