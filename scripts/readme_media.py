#!/usr/bin/env python3
"""Draws the README's logo and placeholder cards into docs/media/.

Usage: python3 scripts/readme_media.py    (needs fontTools)

Colours are the day and night cards of crates/sortie-render/src/ui.rs. Text is
converted to outlines, because GitHub shows an SVG without its fonts.
"""

from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/media"
FONTS = {
    weight: TTFont(ROOT / f"data/fonts/src/B612-{weight}.ttf")
    for weight in ("Regular", "Bold")
}
THEMES = {
    "light": dict(paper="#dde3da", ink="#1b2420", dim="#4a5650", rule="#acb6ab", accent="#a3265e"),
    "dark": dict(paper="#1a211e", ink="#d5dcd2", dim="#9aa69d", rule="#3e4943", accent="#e276a4"),
}

# Right half of an F-16 seen from above, nose up, in logo units.
HALF_JET = [
    (0, -30), (1.6, -23), (2.8, -14), (5, -5), (18, 6), (18, 10), (5, 11),
    (4.6, 15), (11, 21), (11, 24.5), (3.6, 23), (2.6, 27), (0, 27),
]
JET = "M" + "L".join(
    f"{x} {y}" for x, y in HALF_JET + [(-x, y) for x, y in reversed(HALF_JET[1:-1])]
) + "Z"

# file name, width, height, title, what the picture will show
CARDS = [
    ("hero", 1640, 820, "F-16C over the Sierra Nevada", "Large picture, chase or low quarter view"),
    ("cockpit", 800, 450, "Cockpit", "HUD, radar, stores and warning displays"),
    ("afterburner", 800, 450, "Afterburner", "Rear quarter view at full throttle"),
    ("airbase", 800, 450, "Airbase", "Apron, tower, shelters and parked jets"),
    ("hangar", 800, 450, "Hangar", "The jet on its drawing sheet, with a loadout"),
    ("potato", 800, 450, "Potato", "The same view as High, for slow machines"),
    ("high", 800, 450, "High", "The same view as Potato, for a real GPU"),
]


def text(s, x, y, size, fill, weight="Regular", anchor="start"):
    """One line of text as an outline, with its baseline at y."""
    font = FONTS[weight]
    glyphs, cmap = font.getGlyphSet(), font.getBestCmap()
    scale = size / font["head"].unitsPerEm
    names = [cmap[ord(c)] for c in s]
    width = sum(glyphs[n].width for n in names) * scale
    x -= {"start": 0, "middle": width / 2, "end": width}[anchor]
    pen = SVGPathPen(glyphs, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
    for name in names:
        glyphs[name].draw(TransformPen(pen, (scale, 0, 0, -scale, x, y)))
        x += glyphs[name].width * scale
    return f'<path fill="{fill}" d="{pen.getCommands()}"/>'


def svg(width, height, label, body):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" role="img" '
        f'aria-label="{label}"><title>{label}</title>{"".join(body)}</svg>\n'
    )


def logo(t):
    """A sortie as a chart route: out from the runway, round, and back."""
    return svg(396, 120, "Sortie", [
        f'<path d="M30 104C8 70 22 30 62 26M106 40C122 62 100 92 52 104" fill="none" '
        f'stroke="{t["accent"]}" stroke-width="5" stroke-dasharray="11 7"/>',
        f'<path d="M18 110H66" stroke="{t["ink"]}" stroke-width="9"/>',
        f'<path d="{JET}" fill="{t["ink"]}" transform="translate(84 31) rotate(105)"/>',
        # The thin stroke closes the seam between the touching "r" and "t".
        f'<g stroke="{t["ink"]}">' + text("Sortie", 146, 88, 84, t["ink"], "Bold") + "</g>",
    ])


def card(t, width, height, title, note):
    u = width / 800
    m = 16 * u
    grid = "".join(f"M{m} {y:.0f}H{width - m}" for y in range(int(m + 48 * u), int(height - m), int(48 * u)))
    grid += "".join(f"M{x:.0f} {m}V{height - m}" for x in range(int(m + 48 * u), int(width - m), int(48 * u)))
    cx, cy = width / 2, height * 0.36
    return svg(width, height, f"Placeholder: {title}", [
        f'<rect width="{width}" height="{height}" fill="{t["paper"]}"/>',
        f'<path d="{grid}" stroke="{t["rule"]}" stroke-width="{u}" opacity=".45"/>',
        f'<rect x="{m}" y="{m}" width="{width - 2 * m}" height="{height - 2 * m}" fill="none" '
        f'stroke="{t["ink"]}" stroke-width="{1.5 * u}"/>',
        f'<path d="{JET}" fill="{t["ink"]}" transform="translate({cx} {cy}) rotate(60) scale({2.3 * u})"/>',
        text(title, cx, height * 0.70, 32 * u, t["ink"], "Bold", "middle"),
        text(note, cx, height * 0.70 + 30 * u, 17 * u, t["dim"], anchor="middle"),
        text("Placeholder: screenshot to come", cx, height - m - 18 * u, 15 * u, t["accent"], anchor="middle"),
    ])


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, theme in THEMES.items():
        (OUT / f"logo_{name}.svg").write_text(logo(theme))
        for file, *rest in CARDS:
            (OUT / f"{file}_{name}.svg").write_text(card(theme, *rest))


if __name__ == "__main__":
    main()
