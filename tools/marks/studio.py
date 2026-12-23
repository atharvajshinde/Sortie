#!/usr/bin/env python3
"""Draws the studio's logo: docs/media/studio_{dark,light}.svg.

An A with a dot in place of its crossbar, over the name in Archivo. It stands
for the studio and not for one game, so it has one colour and nothing from
Sortie in it. "dark" is for dark backgrounds; the opening card uses that one.

Usage: tools/marks/studio.py   (needs fonttools and brotli)
"""

from pathlib import Path

from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

from pen import PathPen

ROOT = Path(__file__).resolve().parents[2]
WIDTH, HEIGHT = 400, 200
LEGS = [(50, 0), (100, 98), (78, 98), (50, 43), (22, 98), (0, 98)]
DOT, DOT_RADIUS = (50, 84), 13
# How far a circle's Bezier handles reach, as a part of its radius.
ROUND = 0.5523


def polygon(pen, points, x, y, size):
    first, *rest = [(x + a * size / 100, y + b * size / 100) for a, b in points]
    pen.moveTo(first)
    for p in rest:
        pen.lineTo(p)
    pen.closePath()


def circle(pen, x, y, r):
    k = r * ROUND
    pen.moveTo((x + r, y))
    pen.curveTo((x + r, y + k), (x + k, y + r), (x, y + r))
    pen.curveTo((x - k, y + r), (x - r, y + k), (x - r, y))
    pen.curveTo((x - r, y - k), (x - k, y - r), (x, y - r))
    pen.curveTo((x + k, y - r), (x + r, y - k), (x + r, y))
    pen.closePath()


def write(pen, text, size, baseline, spacing, weight):
    font = TTFont(ROOT / "website/fonts/archivo.woff2")
    axes = {a.axisTag: a.defaultValue for a in font["fvar"].axes}
    font = instantiateVariableFont(font, {**axes, "wght": weight})
    glyphs, cmap = font.getGlyphSet(), font.getBestCmap()
    k = size / font["head"].unitsPerEm
    names = [cmap[ord(c)] for c in text]
    total = sum(glyphs[n].width * k + spacing for n in names) - spacing
    x = (WIDTH - total) / 2
    for n in names:
        glyphs[n].draw(TransformPen(pen, (k, 0, 0, -k, x, baseline)))
        x += glyphs[n].width * k + spacing


pen = PathPen()
polygon(pen, LEGS, WIDTH / 2 - 50, 0, 100)
circle(pen, WIDTH / 2 - 50 + DOT[0], DOT[1], DOT_RADIUS)
write(pen, "atharvajshinde", 46, 154, 0.5, 700)
write(pen, "STUDIOS", 17, 190, 11, 500)
for name, color in (("dark", "#eceef0"), ("light", "#15181a")):
    (ROOT / f"docs/media/studio_{name}.svg").write_text(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {WIDTH} {HEIGHT}" role="img" '
        f'aria-label="atharvajshinde studios"><path fill="{color}" d="{pen.data()}"/></svg>\n'
    )
