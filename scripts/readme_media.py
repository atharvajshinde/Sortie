#!/usr/bin/env python3
"""Makes the logo and screenshots of the README and the website in docs/media/, and the game's icon.

Usage: cargo build --release -p sortie-app -p sortie-tools
       python3 scripts/readme_media.py [logo] [web] [web:PICTURE...] [PICTURE...]    (default: all)

Needs fontTools and Pillow. The game takes every screenshot itself, on the
graphics chip: without a window on Linux, in one that shows briefly on Windows. Each picture has a day version for
light pages and a dusk version for dark pages.

Logo colours are the day and night cards of crates/sortie-render/src/ui.rs. Its
text is converted to outlines, because GitHub shows an SVG without its fonts.
"""

import os
import shlex
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from PIL import Image

import trailer

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/media"
WEB_OUT = ROOT / "website/media"
ICON = ROOT / "packaging/io.github.atharvajshinde.Sortie.svg"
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

WINDOWS = os.name == "nt"
GAME = ROOT / ("target/release/sortie.exe" if WINDOWS else "target/release/sortie")
TOOLS = GAME.with_name("sortie-tools.exe" if WINDOWS else "sortie-tools")
# Each game loads the whole map and draws up to 6400 x 3600, so few run at once.
PARALLEL = 2
# Dusk for the test scenes, which take a sun position and not a sky.
DUSK = "--sun 300,-2.5"
# A cold F-15C on its stand, and the pilot looks down at the switches.
STAND = "--aircraft f15c --parked --fixed-step"
SWITCHES = f"{STAND} --keys '+10,Keypad 2*25,+3,Keypad 3*20' --frames 80"
# The same jet during its automatic start.
# A landing without wheels, and a jet that came down beside the runway.
BELLY = "--crash-demo belly --camera chase --fixed-step --frames 60"
WRECK = "--crash-demo wreck --camera chase --fixed-step --frames 1700"
STARTED = f"{STAND} --no-vsync --keys +10,I --frames 2800"

# Twice the size at which a page shows them, for sharp pictures on dense screens.
# name: (window size, crop or None, final size, arguments by day, at dusk)
SHOTS = {
    "cockpit": ("3200x1800", None, "2400x1350",
                "--camera cockpit --frames 40 --sky morning", "--camera cockpit --frames 40 --sky dusk"),
    "f15c_cockpit": ("3200x1800", None, "2400x1350",
                    "--aircraft f15c --camera cockpit --frames 40 --sky morning",
                    "--aircraft f15c --camera cockpit --frames 40 --sky dusk"),
    "fa18c_cockpit": ("3200x1800", None, "2400x1350",
                     "--aircraft fa18c --camera cockpit --frames 40 --sky morning",
                     "--aircraft fa18c --camera cockpit --frames 40 --sky dusk"),
    "f22a_cockpit": ("3200x1800", None, "2400x1350",
                     "--aircraft f22a --camera cockpit --frames 40 --sky morning",
                     "--aircraft f22a --camera cockpit --frames 40 --sky dusk"),
    "f35a_cockpit": ("3200x1800", None, "2400x1350",
                     "--aircraft f35a --camera cockpit --frames 40 --sky morning",
                     "--aircraft f35a --camera cockpit --frames 40 --sky dusk"),
    "tejas_cockpit": ("3200x1800", None, "2400x1350",
                      "--aircraft tejas --camera cockpit --frames 40 --sky morning",
                      "--aircraft tejas --camera cockpit --frames 40 --sky dusk"),
    "xf15_cockpit": ("3200x1800", None, "2400x1350",
                     "--aircraft xf15 --camera cockpit --frames 40 --sky morning",
                     "--aircraft xf15 --camera cockpit --frames 40 --sky dusk"),
    "airbase": ("3200x1800", None, "2400x1350",
                "--scene terrain --view 10350,1165,7900,320,-5 --frames 5",
                "--scene terrain --view 10350,1165,7900,320,-5 --frames 5 --sun 300,1"),
    "switches": ("3200x1800", None, "2400x1350", f"{SWITCHES} --sky noon", f"{SWITCHES} --sky golden_hour"),
    "stand": ("2560x1440", None, "2400x1350", f"{STARTED} --sky morning", f"{STARTED} --sky dusk"),
    "belly": ("2560x1440", None, "2400x1350",
              f"{BELLY} --sky morning", f"{BELLY} --sky dusk"),
    "wreck": ("2560x1440", None, "2400x1350",
              f"{WRECK} --sky morning", f"{WRECK} --sky dusk"),
    "hangar": ("3200x1800", None, "2400x1350",
               "--open-screen hangar/loadout --frames 20", "--open-screen hangar/loadout --frames 20"),
    "potato": ("2560x1440", None, "2400x1350",
               "--tier potato --scene aircraft-chase --time 2 --frames 5",
               f"--tier potato --scene aircraft-chase --time 2 --frames 5 {DUSK}"),
    "high": ("2560x1440", None, "2400x1350",
             "--scene aircraft-chase --time 2 --frames 5",
             f"--scene aircraft-chase --time 2 --frames 5 {DUSK}"),
}



def flown(jet, eye, aim, fov, mate=None, bank=0, place=("sierra", 6000.0, 2600.0, 12000.0, 320.0)):
    """A jet in flight for the camera of the trailer. `eye`, `aim` and `mate`, another jet of the kind, are metres ahead
    of the middle of the jet, to its right and up."""
    return dict(jet=jet, eye=eye, aim=aim, fov=fov, mate=mate, bank=bank, place=place)


FJORD = ("nordland", 55342.0, 400.0, -36425.0, 310.0)
LOW = ("sierra", 6000.0, 1900.0, 12000.0, 320.0)
F16C = flown("f16c", (13, 9, -1), (0, -2, 0), 46)
F15C = flown("f15c", (-15, 12, 3.5), (2, -3, 0), 50)
FA18C = flown("fa18c", (15, -10, -2), (0, 3, 0.5), 48, bank=-35)
TEJAS = flown("tejas", (11, 8, 2.5), (0, -1, 0), 46, bank=-20)
F22A = flown("f22a", (16, 12, 1), (0, -3, 0), 48, mate=(-18, -20, 1))
F35A = flown("f35a", (-13, -10, 2.5), (2, 2, 0), 50, place=FJORD)
BURNER = flown("f16c", (-13, 5, 1.2), (-3, 0, 0), 40)

# Jets in flight. name: (flight, size, options by day, at dusk)
FLIGHTS = {
    "hero": (flown("f16c", (14, 10, -1.5), (-3, -4, 0), 50, mate=(15, -39, 9)), "3280x1640", "--sky golden_hour", "--sky dusk"),
    "afterburner": (BURNER, "2400x1350", "--sky golden_hour", "--sky dusk"),
    "f15c": (F15C, "2400x1350", "--sky golden_hour", "--sky dusk"),
    "fa18c": (FA18C, "2400x1350", "--sky noon", "--sky dusk"),
    "f22a": (F22A, "2400x1350", "--sky dawn", "--sky dusk"),
    "tejas": (TEJAS, "2400x1350", "--sky morning", "--sky dusk"),
    "f35a": (F35A, "2400x1350", "--sky morning", "--sky dusk"),
}

# Wide pictures for the website only, in one light each. name: (flight, options)
WEB_FLIGHTS = {
    "f16c": (F16C, "--sky golden_hour"),
    "f15c": (F15C, "--sky golden_hour"),
    "fa18c": (FA18C, "--sky noon"),
    "f22a": (F22A, "--sky dawn"),
    "f35a": (F35A, "--sky morning"),
    "storm": (flown("f16c", (-14, 10, 1.5), (4, -2, 0.5), 52, place=LOW), "--sky noon --weather storm"),
    "moonlight": (flown("f22a", (-15, -11, 1), (3, 2, 0.6), 52), "--sky moonlight --weather broken"),
}

# Places on a map, taken by sortie-tools, which draws no HUD. name: (map, pose as X,ALT,Z,HDG,PITCH)
MAP_SHOTS = {
    "nordland": ("nordland", "1500,260,13800,60,-6"),
    "lofoten": ("nordland", "-47000,900,-57000,300,-4"),
    "kashmir": ("himalayas", "-13000,2300,9500,38,-6"),
    "nun": ("himalayas", "98500,6900,9500,58,-4"),
}

# Liveries for the website, taken by sortie-tools. name: (jet, livery)
LIVERY_SHOTS = {
    "livery_display": ("f16c", "display"),
    "livery_leader": ("f15c", "leader"),
    "livery_aggressor": ("fa18c", "aggressor"),
    "livery_black": ("f16c", "black"),
    "xf15_standard": ("xf15", "standard"),
    "xf15_metal": ("xf15", "metal"),
    "xf15_test": ("xf15", "test"),
    "xf15_black": ("xf15", "black"),
}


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


def icon(t):
    """The logo's jet and route on a card, for the launcher of the desktop."""
    return svg(128, 128, "Sortie", [
        f'<rect width="128" height="128" rx="3" fill="{t["paper"]}"/>',
        f'<path d="M36 104C8 78 14 36 50 27M108 54C118 78 100 96 70 104" fill="none" '
        f'stroke="{t["accent"]}" stroke-width="6" stroke-dasharray="12 8"/>',
        f'<path d="M26 110H78" stroke="{t["ink"]}" stroke-width="10"/>',
        f'<path d="{JET}" fill="{t["ink"]}" transform="translate(80 40) rotate(105) scale(1.35)"/>',
    ])


def numbers(spec):
    """The numbers in "1200x675" or "1200x675+680+640"."""
    return tuple(int(n) for n in spec.replace("x", "+").split("+"))


def shoot_livery(name):
    """One jet in one livery, from behind."""
    jet, livery = LIVERY_SHOTS[name]
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(
            [TOOLS, "jet-views", "--size", "2400x1350", "--tier", "high", "--aircraft", jet, "--livery", livery,
             "--out", tmp, "clean:rear-quarter"],
            cwd=ROOT, env=os.environ | {"SDL_VIDEODRIVER": "offscreen"}, check=True, timeout=300,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        picture = Image.open(next(Path(tmp).rglob("*.png"))).convert("RGB")
    out = WEB_OUT / f"{name}.webp"
    picture.resize((1600, 900), Image.Resampling.LANCZOS).save(out, quality=88, method=6)
    return out


def shoot_map(name, theme):
    """One place on a map, in the morning or at dusk."""
    terrain, pose = MAP_SHOTS[name]
    sky = "morning" if theme == "light" else "dusk"
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(
            [TOOLS, "map-views", "--size", "3200x1800", "--tier", "high", "--map", terrain, "--sky", sky,
             "--out", tmp, "--pose", f"{name}:{pose}"],
            cwd=ROOT, env=os.environ | {"SDL_VIDEODRIVER": "offscreen"}, check=True, timeout=300,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        picture = Image.open(next(Path(tmp).rglob("*.png"))).convert("RGB")
    out = OUT / f"{name}_{theme}.jpg"
    picture.resize((2400, 1350), Image.Resampling.LANCZOS).save(out, quality=86, optimize=True, progressive=True)
    return out


def shoot_flight(name, theme):
    """Lets the game fly a stage of the trailer for a moment and keeps the last picture."""
    if theme == "web":
        (flight, options), size = WEB_FLIGHTS[name], "3840x1684"
    else:
        flight, size, day, dusk = FLIGHTS[name]
        options = day if theme == "light" else dusk
    if "--weather" not in options:
        options += " --weather scattered"
    theatre, x, height, z, heading = flight["place"]
    mates = []
    if flight["mate"]:
        ahead, right, up = flight["mate"]
        at = trailer.ahead_of(x, z, heading, ahead, right)
        mates.append(trailer.foe(flight["jet"], round(at[0], 1), height + up, round(at[1], 1), heading, 230.0)
                     .replace("friendly: false", "friendly: true"))
    way = [trailer.fly(-1, height=height)]
    if flight["bank"]:
        way.append(trailer.fly(0.6, flight["bank"], climb=3, pull=0.5))
    sky = options.split()[1]
    scene = trailer.Scene("", [("all", trailer.beside(flight["eye"], flight["aim"], flight["fov"]), 9, 0.0)], start=0.05,
                          mission=trailer.stage(theatre, sky, flight["jet"], x, height, z, heading, 230.0, mates), flight=way)
    with tempfile.TemporaryDirectory() as tmp:
        trailer.OUT = Path(tmp)
        config = Path(tmp, name, theme, "sortie")
        config.mkdir(parents=True)
        (config / "settings.ron").write_text("(flight_hints: false, radio_calls: false, air_effects: Realistic, pilot: (wind: Calm))")
        reel, raw = Path(tmp, f"{name}-{theme}.ron"), Path(tmp, f"{name}-{theme}.png")
        reel.write_text(scene.reel())
        env = os.environ | {"XDG_CONFIG_HOME": str(config.parent), "SORTIE_DATA": str(trailer.make_data(f"{name}-{theme}", scene)),
                            "SDL_VIDEODRIVER": "offscreen", "SDL_AUDIODRIVER": "dummy"}
        subprocess.run(
            [GAME, "--mission", "00_trailer", "--reel", reel, *options.split()[2:], "--tier", "high", "--size", size,
             "--render-scale", "1", "--plain", "--cinema", "off", "--motion-blur", "off", "--fixed-step", "--no-vsync",
             "--frames", "150", "--screenshot", raw],
            cwd=ROOT, env=env, check=True, timeout=300, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        picture = Image.open(raw).convert("RGB")
    if theme == "web":
        return save_web(name, picture)
    out = OUT / f"{name}_{theme}.jpg"
    picture.save(out, quality=86, optimize=True, progressive=True)
    return out


def save_web(name, picture):
    """A second, smaller file is for small screens."""
    for width, end in ((picture.width, ""), (1600, "-1600")):
        out = WEB_OUT / f"{name}{end}.webp"
        height = round(picture.height * width / picture.width)
        picture.resize((width, height), Image.Resampling.LANCZOS).save(out, quality=90, method=6)
    return out


def shoot(job):
    """Takes one screenshot and writes it."""
    name, theme = job
    if name in (WEB_FLIGHTS if theme == "web" else FLIGHTS):
        return shoot_flight(name, theme)
    if name in MAP_SHOTS:
        return shoot_map(name, theme)
    if name in LIVERY_SHOTS:
        return shoot_livery(name)
    window, crop, size, day, dusk = SHOTS[name]
    args = day if theme == "light" else dusk
    args = shlex.split(args)
    if "--tier" not in args:
        args += ["--tier", "high"]
    with tempfile.TemporaryDirectory() as tmp:
        # A config folder of its own: the player's settings must not show.
        config = Path(tmp, "sortie")
        config.mkdir()
        night = str(theme == "dark").lower()
        (config / "settings.ron").write_text(f"(night_cards: {night}, flight_hints: false)")
        raw = Path(tmp, "shot.png")
        env = os.environ | {"XDG_CONFIG_HOME": tmp, "SDL_AUDIODRIVER": "dummy"}
        if not WINDOWS:
            env["SDL_VIDEODRIVER"] = "offscreen"
        else:
            # The window must not take the keyboard from whoever is typing.
            env["SDL_WINDOW_NO_ACTIVATION_WHEN_SHOWN"] = "1"
        # A gamepad must not take part.
        for hint in ("SDL_XINPUT_ENABLED", "SDL_DIRECTINPUT_ENABLED", "SDL_JOYSTICK_HIDAPI", "SDL_JOYSTICK_RAWINPUT"):
            env[hint] = "0"
        subprocess.run(
            [GAME, "--size", window, "--render-scale", "1", *args, "--screenshot", raw],
            cwd=ROOT, env=env, check=True, timeout=300, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        picture = Image.open(raw).convert("RGB")
        if picture.size != numbers(window):
            sys.exit(f"{name}: asked for {window}, the game drew {picture.size}")
        if crop:
            w, h, x, y = numbers(crop)
            picture = picture.crop((x, y, x + w, y + h))
        if picture.size != numbers(size):
            picture = picture.resize(numbers(size), Image.Resampling.LANCZOS)
        out = OUT / f"{name}_{theme}.jpg"
        picture.save(out, quality=86, optimize=True, progressive=True)
    return out


def main():
    wanted = sys.argv[1:] or ["logo", *FLIGHTS, *SHOTS, *MAP_SHOTS, "web"]
    web = [*WEB_FLIGHTS, *LIVERY_SHOTS]
    known = ["logo", "web", *FLIGHTS, *SHOTS, *MAP_SHOTS, *(f"web:{name}" for name in web)]
    unknown = [w for w in wanted if w not in known]
    if unknown:
        sys.exit(f"unknown picture: {', '.join(unknown)}")
    OUT.mkdir(parents=True, exist_ok=True)
    WEB_OUT.mkdir(parents=True, exist_ok=True)
    if "logo" in wanted:
        for name, theme in THEMES.items():
            (OUT / f"logo_{name}.svg").write_text(logo(theme))
        ICON.write_text(icon(THEMES["light"]))
    jobs = [(w, theme) for w in wanted if w in FLIGHTS or w in SHOTS or w in MAP_SHOTS for theme in THEMES]
    jobs += [(name, "web") for name in web if "web" in wanted or f"web:{name}" in wanted]
    with ThreadPoolExecutor(PARALLEL) as pool:
        for out in pool.map(shoot, jobs):
            print(f"{out.relative_to(ROOT)}  {out.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
