#!/usr/bin/env python3
"""Records the trailer: pictures of the game only, cut to music of its own.

The whole trailer and the short one for Reddit, again from nothing:

       cargo build --release -p sortie-app && python3 scripts/trailer.py all

Parts of it, where SIZE is draft (640x360) or full (1920x1080) and LOOK is cinema or normal:

       python3 scripts/trailer.py SIZE LOOK [SCENE...]          records scenes
       python3 scripts/trailer.py rushes SIZE LOOK [SCENE...]   each scene alone, to look at
       python3 scripts/trailer.py cut SIZE LOOK                 joins the scenes and the music, both films
       python3 scripts/trailer.py end SIZE LOOK                 draws only the end of finished films again
       python3 scripts/trailer.py sheet SIZE LOOK               one picture of each shot

Everything goes to .scratch/trailer/ (or $TRAILER_OUT). $TRAILER_LANE is a command that each recording is run
through, for a computer that is shared. Needs ffmpeg, rsvg-convert, Pillow and numpy.
A scene is one flight. Its reel (crates/sortie-app/src/reel.rs) says how the jet flies and which camera, most of
them bolted to a jet, sees it when; the trailer takes its shots in an order of its own. The game draws without a
window, picture by picture, on High, so its speed does not show in the video. Pictures are not changed.
The last card is drawn here; the music comes from scripts/film_music.py.
"""

import io
import math
import os
import re
import shlex
import shutil
import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

from film_music import SR, master, write_wav

ROOT = Path(__file__).resolve().parent.parent
OUT = Path(os.environ.get("TRAILER_OUT", ROOT / ".scratch/trailer"))
GAME = ROOT / "target/release/sortie"
SITE = "atharvajshinde.github.io/Sortie"
SOURCE = "github.com/atharvajshinde/Sortie"
FPS = 30
SIZES = {"draft": (640, 360), "full": (1920, 1080)}
PICTURE = SIZES["full"]
BEAT = 12
"""Pictures of one beat: the music has 150 a minute."""

# Eye point of each pilot: metres ahead of the middle of the jet and above it.
EYES = {"f16c": (3.92, 0.85), "f15c": (5.72, 1.0), "fa18c": (5.0, 1.0), "f22a": (6.38, 0.93), "f35a": (5.07, 0.84), "tejas": (3.72, 0.84), "xf15": (5.72, 1.0)}


def mount(kind, eye, aim, fov):
    """Places are metres ahead of the middle of the aircraft, to its right and up."""
    return f"{kind}((eye: {tuple(map(float, eye))}, aim: {tuple(map(float, aim))}, fov: {float(fov)}))"


def on(eye, aim, fov=70):
    return mount("On", eye, aim, fov)


def on_foe(eye, aim, fov=70):
    return mount("OnFoe", eye, aim, fov)


def on_missile(eye, aim, fov=70):
    return mount("OnMissile", eye, aim, fov)


def beside_pilot(eye, aim=(0, 0, 0), fov=45):
    return mount("BesidePilot", eye, aim, fov)


def beside(eye, aim=(0, 0, 0), fov=45):
    return mount("Beside", eye, aim, fov)


def beside_foe(eye, aim=(0, 0, 0), fov=45):
    return mount("BesideFoe", eye, aim, fov)


def stands(lead_s, right, up, fov=50):
    return f"Stands(lead_s: {float(lead_s)}, right: {float(right)}, up: {float(up)}, fov: {float(fov)})"


def face(jet, side=1, near=1.0, fov=60):
    ahead, up = EYES[jet]
    return on((ahead + 0.48 * near, side * 0.36 * near, up + 0.12), (ahead - 0.17, -0.05 * side, up), fov)


def visor(jet, fov=27):
    ahead, up = EYES[jet]
    return on((ahead + 0.53, 0.26, up + 0.26), (ahead - 0.02, 0.0, up + 0.05), fov)


def foe(jet, x, alt, z, heading, speed, drone=True, south=0):
    # Its circle is far ahead, so that it flies straight; it begins 2800 m north of the middle.
    far = ahead_of(x, z, heading, 60_000, 0)
    return (f'EnemySpawn(callsign: "BANDIT 1", aircraft: Some("{jet}"), friendly: false, render_x_m: {x}, '
            f"altitude_m: {alt}, render_z_m: {z}, heading_deg: {heading}, speed_mps: {speed}, flares: 0, "
            f"aim9_count: 0, drone: {str(drone).lower()}, patrol_m: Some(({far[0]:.0f}.0, {alt}, {far[1] + south:.0f}.0)))")


def stage(theatre, sky, jet, x, alt, z, heading, speed, foes=()):
    """A start in a chosen place, without orders."""
    start = (f"Airborne(render_x_m: {x}, altitude_m: {alt}, render_z_m: {z}, heading_deg: {heading}, "
             f"speed_mps: {speed})")
    return f"""MissionDesc(
    id: "00_trailer", title: "Trailer", kind: Combat, theatre: "{theatre}", sky: "{sky}", aircraft: Some("{jet}"),
    briefing: "", script_file: "mission.lua", seed: 11, exam: true,
    player_start: {start}, waypoints: [], enemies: [{", ".join(foes)}],
)"""


def ahead_of(x, z, heading, ahead, right):
    a = math.radians(heading)
    return x + math.sin(a) * ahead + math.cos(a) * right, z - math.cos(a) * ahead + math.sin(a) * right


class Scene:
    """`shots` are (name, camera, seconds, drama); they follow each other from `start` on, the seconds that the
    flight runs before without being drawn. `flight`, `acts` and `glances` count from the first shot."""

    def __init__(self, args, shots, start=1.5, mission="", flight=(), acts=(), glances=(), wind="Light", cameras=()):
        self.args, self.shots, self.start, self.mission = args, shots, start, mission
        self.flight, self.acts, self.glances, self.wind = flight, acts, glances, wind
        # Cameras of the film of the eclipse that stand elsewhere here.
        self.cameras = dict(cameras)

    def length(self):
        return sum(s[2] for s in self.shots)

    def frame_of(self, name):
        at = 0.0
        for n, _, length, _ in self.shots:
            if n == name:
                return round(at * FPS), round(length * FPS)
            at += length
        raise KeyError(name)

    def reel(self):
        at, shots = self.start, []
        for i, (_, camera, length, drama) in enumerate(self.shots):
            # Half a picture early, so that rounding never leaves one of the shot before.
            shots.append(f"(at: {0.0 if i == 0 else at - 0.5 / FPS:.4f}, camera: {camera}, drama: {float(drama)})")
            at += length
        s = self.start
        flight = ", ".join(f"(at: {k[0] + s:.2f}, " + ", ".join(f"{name}: {float(v)}" for name, v in k[1].items()) + ")"
                           for k in self.flight)
        acts = ", ".join(f"({a + s:.2f}, {b + s:.2f}, {what})" for a, b, what in self.acts)
        looks = ", ".join(f"(at: {t + s:.2f}, right: {float(r)}, up: {float(u)})" for t, r, u in self.glances)
        return f"Reel(shots: [{', '.join(shots)}], flight: [{flight}], acts: [{acts}], glances: [{looks}])"


B = BEAT / FPS
"""Seconds of a beat."""

def fly(at, bank=0, **more):
    """How the jet flies at a moment: `climb` in degrees or `height` in metres above the sea, `pull` and `throttle`."""
    return at, {"bank": bank, "throttle": 1.0} | more


DUEL = stage("sierra", "dusk", "f16c", 6000.0, 5200.0, 12000.0, 320.0, 250.0,
             [foe("fa18c", *(lambda p: (round(p[0], 1), 5210.0, round(p[1], 1)))(ahead_of(6000.0, 12000.0, 320.0, 1300, 10)), 320.0, 235.0)])
"""One shot at a jet ahead. It flies the same each time, so three scenes can see the same missile."""

# The visor from so near that the black sun shows on a small screen.
VISOR = "eye: (6.18, 0.24, 1.24), aim: (5.754, 0.013, 1.032), fov: 10.0"


def to_sky(right, up, fov):
    """A camera far ahead of the jet, so that only sky is before it: degrees from the nose, and height of the picture."""
    a, e = math.radians(right), math.radians(up)
    way = (100 * math.cos(e) * math.cos(a), 100 * math.cos(e) * math.sin(a), 100 * math.sin(e))
    return f"eye: (40.0, 0.0, 0.0), aim: ({40 + way[0]:.3f}, {way[1]:.3f}, {way[2]:.3f}), fov: {fov}"


SCENES = {
    # Standing on the runway, then full reheat and up.
    "start": Scene("--aircraft f16c --runway --sky golden_hour", [
        ("visor", visor("f16c", 24), 5 * B, 0.0),
        ("ahead", on((3.0, -0.62, 1.35), (30.0, 1.0, 1.0), 62), 4 * B, 0.0),
        ("eyes", face("f16c", 1, 0.9, 50), 4 * B, 0.0),
    ], start=1.5, flight=[fly(0, throttle=0.0)], glances=[(0, 0, 0), (2 * B, 18, 6), (4 * B, 0, 2)]),
    "light": Scene("--aircraft f16c --runway --sky golden_hour", [
        ("wing", on((-2.6, 4.3, 0.55), (-5.5, 0.0, 0.0), 66), 12 * B, 0.5),
    ], start=1.0, flight=[fly(-1.0, throttle=0.0), fly(0.0, throttle=0.0), fly(0.1)]),
    "takeoff": Scene("--aircraft f16c --runway --sky golden_hour", [
        ("nozzle", on((-3.6, 0.75, 0.75), (-7.5, -0.15, -0.35), 60), 3 * B, 0.9),
        ("under", on((3.9, 0.35, -1.05), (-8.0, 0.0, -0.9), 74), 3 * B, 1.0),
        ("face", face("f16c"), 2 * B, 0.7),
        ("pass", stands(1.0, 9, 1.0, 62), 4 * B, 0.8),
        ("wing", on((-2.6, 4.3, 0.55), (-5.5, 0.0, 0.0), 66), 2 * B, 0.8),
        ("tail", on((-5.2, 0.5, 2.7), (5.0, 0.0, 0.6), 68), 4 * B, 0.8),
        ("burner", on((-2.4, 0.9, 1.0), (-9.0, -0.3, -0.4), 72), 4 * B, 0.8),
    ], start=9.5, flight=[fly(-9.5), fly(1.0), fly(2.3, climb=14), fly(4.4, climb=28), fly(6.5, climb=28), fly(7.7, -75, climb=26, pull=0.4), fly(12, -75, climb=22, pull=0.4)],
        acts=[(4.8, 30, "GearUp")], glances=[(0, 0, 4)], wind="Calm"),
    # Very low over the water between the walls.
    "fjord": Scene("", [
        ("fin", on((-5.0, 0.55, 2.3), (8.0, 0.0, -0.4), 72), 4 * B, 0.8),
        ("pass", stands(0.75, 14, -6.0, 70), 4 * B, 1.0),
        ("belly", on((3.0, 0.0, -1.35), (-7.0, 0.0, -1.0), 84), 3 * B, 1.0),
        ("face", face("f35a"), 2 * B, 0.7),
        ("wing", on((-1.8, 5.0, 0.5), (-6.0, 0.0, 0.2), 66), 3 * B, 0.9),
        ("side", on((5.9, -1.7, 0.7), (-8.0, -3.2, -0.6), 74), 3 * B, 0.9),
        ("pass2", stands(0.8, -12, 4.0, 66), 4 * B, 1.0),
        ("burner", on((-2.2, 1.6, 1.4), (-10.0, -0.2, -0.3), 74), 3 * B, 0.9),
    ], start=1.0, mission=stage("nordland", "morning", "f35a", 55342.0, 14.0, -36425.0, 310.0, 270.0),
        flight=[fly(-1.0, height=13), fly(3.4, height=13), fly(4.6, 60, height=20), fly(5.8, 60, height=30), fly(7.2, -60, height=45), fly(8.8, -60, height=70), fly(10, 0, height=110)],
        glances=[(0, 0, 4), (4.0, 34, 8)]),
    # Hard turns between the peaks.
    "peaks": Scene("", [
        ("side", on((7.4, -1.7, 1.1), (-8.0, -3.1, 0.2), 72), 3 * B, 0.9),
        ("wing", on((-2.6, 6.3, 0.9), (-8.0, 0.0, 0.7), 66), 3 * B, 0.9),
        ("face", face("f15c"), 2 * B, 0.8),
        ("tail", on((-7.4, -1.35, 3.1), (8.0, 0.3, 0.9), 62), 4 * B, 0.9),
        ("pass", stands(0.8, 14, 5.0, 60), 4 * B, 1.0),
        ("burner", on((-2.6, 0.0, 1.75), (-10.0, 0.0, -0.5), 74), 3 * B, 0.9),
        ("roll", on((-7.4, -1.35, 3.1), (8.0, 0.3, 0.9), 62), 5 * B, 0.9),
    ], start=1.0, mission=stage("nordland", "golden_hour", "f15c", 58000.0, 900.0, -34500.0, 310.0, 270.0),
        flight=[fly(-1.0), fly(0.6, 78, climb=4, pull=0.5), fly(2.4, 78, climb=4, pull=0.5), fly(4.0, -78, climb=6, pull=0.5), fly(6.2, -78, climb=8, pull=0.5), fly(7.4, 0, climb=14), fly(9.4, 360, climb=14)],
        glances=[(0, 0, 4), (2.0, 40, 14)]),
    # Behind an enemy: gun, missile, a burning jet.
    "gun": Scene("", [
        ("hunted", on_foe((4.2, 0.9, 1.5), (-30.0, 0.0, 0.2), 40), 4 * B, 0.8),
        ("over", on((-1.5, 3.0, 1.7), (30.0, 0.8, 1.2), 56), 3 * B, 1.0),
        ("face", face("f22a"), 2 * B, 1.0),
        ("struck", beside_foe((-13.0, 7.0, 3.0), (0.0, 0.0, 0.0), 50), 4 * B, 1.0),
        ("falls", beside_foe((16.0, -9.0, 3.0), (0.0, 0.0, 0.0), 50), 6 * B, 0.8),
    ], start=1.0, mission=stage("sierra", "golden_hour", "f22a", 6000.0, 4197.5, 12000.0, 320.0, 225.0,
                               [foe("f15c", *(lambda p: (round(p[0], 1), 4203.0, round(p[1], 1)))(ahead_of(6000.0, 12000.0, 320.0, 48, 1)), 320.0, 225.0, south=2800)]),
        flight=[fly(-1.0, height=4194, throttle=0.66)], acts=[(0.3, 5.2, "Gun")]),
    "missile": Scene("--loadout intercept", [
        ("rail", on((-1.7, 4.0, 0.5), (10.0, 4.95, -0.35), 68), 4 * B, 0.7),
        ("far", on((-1.7, 4.0, 0.5), (10.0, 4.95, -0.35), 68), 3 * B, 0.7),
        ("nose", on_missile((1.75, 0.0, 0.0), (20.0, 0.0, 0.0), 34), 5 * B, 0.7),
    ], start=1.0, mission=DUEL, flight=[fly(-1.0, throttle=0.75)], acts=[(0.4, 0.42, "Missile")]),
    "hit": Scene("--loadout intercept", [
        ("hit", beside_foe((17.0, 12.0, 3.0), (-2.0, 0.0, 0.0), 50), 6 * B, 1.0),
        ("falls", beside_foe((22.0, 8.0, 5.0), (0.0, 0.0, 0.0), 40), 6 * B, 0.9),
    ], start=4.0, mission=DUEL, flight=[fly(-4.0, throttle=0.75)], acts=[(-2.6, -2.58, "Missile")]),
    "flares": Scene("", [
        ("back", on((3.4, 0.0, 2.1), (-14.0, 0.0, -1.0), 70), 3 * B, 0.9),
        ("break", stands(0.6, 38, -10.0, 40), 5 * B, 1.0),
        ("face", face("fa18c", -1), 2 * B, 0.9),
        ("belly", on((3.4, 0.0, -1.5), (-9.0, 0.0, -1.4), 80), 3 * B, 0.9),
    ], start=1.0, mission=stage("nordland", "dusk", "fa18c", 56000.0, 1700.0, -36000.0, 310.0, 260.0),
        flight=[fly(-1.0), fly(0.9, climb=4), fly(1.8, 85, climb=6, pull=0.9), fly(30, 85, climb=6, pull=0.9)],
        acts=[(k * 0.17, k * 0.17 + 0.016, "Flare") for k in range(30)], glances=[(0, 0, 4), (2.4, -45, 14)]),
    "eject": Scene("--aircraft f16c", [
        ("seat", on((7.2, 1.3, 2.1), (2.0, 0.0, 1.5), 78), 2 * B, 1.0),
        ("rocket", beside_pilot((-3.2, 4.2, 1.2), (0.0, 0.0, -0.3), 62), 3 * B, 1.0),
        ("man", beside_pilot((4.4, 3.6, 0.6), (-0.6, 0.0, 0.8), 62), 7 * B, 0.7),
        ("chute", beside_pilot((-9.0, 9.0, -1.0), (0.0, 0.0, 4.0), 60), 6 * B, 0.3),
    ], start=1.5, mission=stage("sierra", "golden_hour", "f16c", 6000.0, 3800.0, 12000.0, 320.0, 190.0),
        flight=[fly(-1.5, throttle=0.6), fly(0, 25, climb=-6, throttle=0.6), fly(30, 25, climb=-10, throttle=0.6)], acts=[(0.12, 9, "Eject")]),
    "xf15": Scene("", [
        ("fin", on((-7.4, -1.35, 3.1), (8.0, 0.3, 0.9), 60), 5 * B, 0.9),
        ("side", on((7.6, -1.6, 1.1), (-8.0, -3.0, 0.2), 70), 3 * B, 0.9),
        ("burner", on((-2.6, 0.0, 1.75), (-10.0, 0.0, -0.5), 72), 3 * B, 0.9),
        ("wing", on((-2.6, 6.3, 0.9), (-8.0, 0.0, 0.7), 66), 3 * B, 0.9),
        ("pilot", face("xf15"), 2 * B, 0.9),
        ("pass", stands(0.7, 16, 4.0, 50), 3 * B, 1.0),
    ], start=1.0, mission=stage("sierra", "golden_hour", "xf15", 6000.0, 7000.0, 14000.0, 300.0, 420.0),
        flight=[fly(-1.0), fly(0.0, climb=2), fly(2.0, 360, climb=2), fly(3.4, 430, climb=4, pull=0.4), fly(30, 430, climb=4, pull=0.4)],
        glances=[(0, 0, 4), (4.6, 36, 14)]),
    # The film of 21_moon_shadow from its second 18 on.
    "moon": Scene("--mission 21_moon_shadow --film-at 18", [
        ("before", "", 1.0, 0), ("visor", "", 3.0, 0), ("sun", "", 2.5, 0), ("fin", "", 2.5, 0), ("ring", "", 2.5, 0),
    ], start=0.05, cameras={"visor": VISOR}),
    # A picture of the same eclipse without the jet, for behind the last card.
    "sky": Scene("--mission 21_moon_shadow --film-at 22", [("all", "", 0.1, 0)], start=0.05,
                 cameras={"sun": to_sky(-6.0, 15.7, 10.0)}),
}

CUTS = {"trailer": [
    ("start", "visor", 5), ("start", "ahead", 4), ("start", "eyes", 3),
    ("light", "wing", 2, 5), ("takeoff", "under", 2), ("takeoff", "face", 1), ("takeoff", "pass", 2, 1.4), ("takeoff", "tail", 3, 0.5),
    ("fjord", "fin", 2), ("fjord", "pass", 2, 1), ("fjord", "belly", 2, 1), ("fjord", "face", 1), ("fjord", "side", 2, 0.5), ("fjord", "wing", 2, 1),
    ("fjord", "pass2", 2, 1), ("fjord", "burner", 2),
    ("missile", "rail", 2.5, 0.5), ("missile", "nose", 0.5, 41 / 12), ("hit", "hit", 3, 3), ("hit", "falls", 3),
    ("peaks", "side", 2), ("peaks", "burner", 1), ("peaks", "pass", 2, 1.2), ("peaks", "roll", 3, 1),
    ("gun", "face", 1), ("gun", "hunted", 2.5, 1.2), ("gun", "over", 1.5), ("gun", "struck", 2), ("gun", "falls", 3),
    ("flares", "break", 2, 0.5), ("flares", "belly", 1), ("flares", "face", 1),
    ("eject", "seat", 2), ("eject", "rocket", 2.5), ("eject", "man", 6.5), ("eject", "chute", 3),
    # Shorter and shorter, until all stops.
    ("xf15", "fin", 2), ("xf15", "pass", 1, 1.1), ("takeoff", "burner", 1, 1), ("peaks", "wing", 1), ("xf15", "side", 1), ("xf15", "burner", 1), ("fjord", "wing", 1), ("xf15", "pilot", 1), ("flares", "face", 1), ("peaks", "tail", 1),
    ("fjord", "fin", 0.5, 1), ("takeoff", "burner", 0.5), ("fjord", "belly", 0.5), ("xf15", "wing", 0.5), ("hit", "falls", 0.5, 4), ("peaks", "wing", 0.5),
    ("flares", "break", 0.5, 1.25), ("xf15", "burner", 0.5, 2), ("takeoff", "wing", 0.5), ("gun", "hunted", 0.5, 2), ("fjord", "burner", 0.5, 2), ("gun", "face", 0.5, 1),
    ("peaks", "burner", 0.5, 2), ("xf15", "pilot", 0.5, 1), ("takeoff", "face", 0.5, 1), ("xf15", "fin", 0.5, 4),
    # The sun goes out one second into the first of these. Then a blow for each: the black sun, the jet under it, the card.
    ("moon", "visor", 7.5), ("moon", "sun", 6), ("moon", "fin", 5),
], "reddit": [
    ("moon", "sun", 4), ("eject", "seat", 2), ("eject", "man", 4), ("fjord", "belly", 2, 1), ("fjord", "pass", 2, 1), ("takeoff", "pass", 2, 1.4),
    ("missile", "rail", 2.5, 0.5), ("missile", "nose", 0.5, 41 / 12), ("hit", "hit", 3, 3), ("peaks", "roll", 3, 1), ("flares", "break", 2, 0.5),
    ("fjord", "burner", 1), ("xf15", "burner", 1), ("peaks", "side", 1), ("gun", "hunted", 1.5, 1.6), ("gun", "falls", 1.5), ("fjord", "side", 1), ("hit", "falls", 1), ("takeoff", "tail", 1, 1), ("xf15", "fin", 1),
    ("moon", "fin", 5),
]}
"""Scene, shot and beats, in the order of each film."""
LOOKS = {"cinema": "on", "normal": "off"}
"""Every scene can be recorded in both: the game's cinema mode and its normal colours."""
FINAL = "cinema"
"""The look of the finished films."""
CARD_FRAMES = {"trailer": 150, "reddit": 120}
"""Pictures from the last chord on."""
SKY_COMES_S, LOGO_S, SITE_S, SOURCE_S = (-0.75, 0.4), (0.0, 0.4), (0.6, 0.3), (0.7, 0.3)
"""When a part of the card begins, seconds after the last chord, and how long it takes."""
CARD_OUT_S = 0.4
THREADS = shlex.split(os.environ.get("TRAILER_THREADS", ""))
"""For ffmpeg, such as `-threads 4`, on a computer that is busy."""


QUIET = """function step(ctx)
    return { status = "active", objective = "", message = "", completed_stages = 0 }
end
"""


def make_data(name, scene):
    """The game's data with one more mission, the stage."""
    data = OUT / "game-data" / name
    shutil.rmtree(data, ignore_errors=True)
    (data / "missions").mkdir(parents=True)
    for entry in (ROOT / "data").iterdir():
        if entry.name != "missions":
            (data / entry.name).symlink_to(entry)
    for entry in (ROOT / "data/missions").iterdir():
        (data / "missions" / entry.name).symlink_to(entry)
    if scene.mission:
        (data / "missions/00_trailer").mkdir()
        (data / "missions/00_trailer/mission.ron").write_text(scene.mission)
        (data / "missions/00_trailer/mission.lua").write_text(QUIET)
    if scene.cameras:
        # A copy of the film with some of its cameras elsewhere. The film in the game stays as it is.
        folder = data / "missions/21_moon_shadow"
        folder.unlink()
        folder.mkdir()
        for entry in (ROOT / "data/missions/21_moon_shadow").iterdir():
            (folder / entry.name).symlink_to(entry)
        film = (folder / "film.ron").read_text()
        for camera, mount in scene.cameras.items():
            film, found = re.subn(rf'"{camera}": \(mount: \(.*?fov: [\d.]+\)', f'"{camera}": (mount: ({mount})', film)
            assert found == 1, camera
        if name == "sky":
            film = re.sub(r"blows: \[.*?\],", "blows: [],", film)
        (folder / "film.ron").unlink()
        (folder / "film.ron").write_text(film)
    return data


def record(size, look, name):
    scene = SCENES[name]
    folder = OUT / size / look / name
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    # A config folder of its own: the player's settings must not show.
    config = OUT / "config/sortie"
    config.mkdir(parents=True, exist_ok=True)
    (config / "settings.ron").write_text(f"(flight_hints: false, radio_calls: false, pilot: (mouse_steering: Off, wind: {scene.wind}))")
    args = shlex.split(scene.args)
    if scene.mission:
        args = ["--mission", "00_trailer", *args]
    if scene.shots[0][1]:
        (folder / "reel.ron").write_text(scene.reel())
        args += ["--reel", folder / "reel.ron"]
    env = os.environ | {
        "XDG_CONFIG_HOME": str(OUT / "config"), "XDG_DATA_HOME": str(OUT / "data"),
        "SORTIE_DATA": str(make_data(name, scene)), "SDL_VIDEODRIVER": "offscreen", "SDL_AUDIODRIVER": "dummy",
    }
    lane = shlex.split(os.environ.get("TRAILER_LANE", ""))
    with (OUT / f"{size}-{look}-{name}.log").open("w") as log:
        done = subprocess.run(
            [*lane, GAME, *args, "--tier", "high", "--size", "{}x{}".format(*SIZES[size]), "--no-vsync", "--plain",
             "--render-scale", "1", "--cinema", LOOKS[look], "--motion-blur", "full", "--frames", str(round(scene.length() * FPS)), "--record", folder,
             "--record-from", str(scene.start)],
            cwd=ROOT, env=env, stdout=log, stderr=log)
    if done.returncode:
        sys.exit(f"the game stopped with {done.returncode}: see {log.name}")
    # Single pictures of the full size would fill the disk.
    ffmpeg("-r", FPS, "-i", folder / "%05d.png", "-c:v", "libx264", "-crf", 5, "-preset", "veryfast", "-pix_fmt", "yuv444p",
           folder / "pictures.mp4")
    for picture in folder.glob("*.png"):
        picture.unlink()


def pictures(size, look, scene, first, count, form="rgb24"):
    """Raw pictures of a scene, `count` from the one numbered `first`, counted from 0."""
    raw = subprocess.run(["ffmpeg", "-v", "error", "-ss", f"{max(first - 0.5, 0) / FPS:.4f}", "-i",
                          OUT / size / look / scene / "pictures.mp4", "-frames:v", str(count), "-pix_fmt", form, "-f",
                          "rawvideo", "-"], check=True, capture_output=True).stdout
    width, height = SIZES[size]
    assert len(raw) == count * width * height * 3, f"{scene} lacks pictures from {first} on"
    return raw


def picture(size, look, scene, number):
    return Image.frombytes("RGB", SIZES[size], pictures(size, look, scene, number, 1))


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, args)], check=True)


def drawing(svg, height):
    """An SVG file as a picture."""
    raw = subprocess.run(["rsvg-convert", "-h", str(height), svg], check=True, capture_output=True).stdout
    return Image.open(io.BytesIO(raw)).convert("RGBA")


def marks(page):
    """The official logos of Rust and of the Open Source Initiative, only made smaller, in a corner."""
    folder = ROOT / "scripts/trailer_marks"
    high, right, bottom = 104, 1890, 1058
    osi = Image.open(folder / "osi_greyscale_for_use_on_dark_backgrounds_logo_0.png").convert("RGB")
    osi = osi.resize((round(high * osi.width / osi.height), high), Image.LANCZOS)
    # The ground of the file is black: as light on the sky it adds nothing, and the logo stays as it is.
    light = Image.new("RGB", PICTURE)
    light.paste(osi, (right - osi.width, bottom - high))
    # The black logo needs a light ground, with room round it.
    wide = 62
    disc = Image.new("RGBA", (4 * wide, 4 * wide), (0, 0, 0, 0))
    ImageDraw.Draw(disc).ellipse((0, 0, 4 * wide - 1, 4 * wide - 1), "#d5dcd2")
    disc = disc.resize((wide, wide), Image.LANCZOS)
    drawn = drawing(folder / "rust-logo-blk.svg", 1000).getchannel("A").getbbox()
    rust = drawing(folder / "rust-logo-blk.svg", round(1000 * wide / 1.7 / (drawn[2] - drawn[0])))
    disc.alpha_composite(rust, ((wide - rust.width) // 2, (wide - rust.height) // 2))
    page.alpha_composite(disc, (right - osi.width - wide - 14, bottom - round(.61 * high) - wide // 2))
    return light


def eased(t, when):
    """How far a part of the card is at `t` seconds after the last chord, 0 to 1, soft at both ends."""
    x = min(max((t - when[0]) / when[1], 0), 1)
    return x * x * (3 - 2 * x)


def ending(size, look, last, count):
    """Pictures of the last shot, `last`, and `count` of the card, which begins with the last chord: the black sun,
    still there and slowly nearer, the logo and the addresses."""
    sky = Image.frombytes("RGB", SIZES[size], pictures(size, look, "sky", 2, 1)).resize(PICTURE, Image.LANCZOS)
    ys, xs = np.where(np.asarray(sky.convert("L")) > 200)
    sun = (xs.min() + xs.max() + 1) / 2, (ys.min() + ys.max() + 1) / 2
    # The sky is darker behind the words, by height only.
    y = np.linspace(0, 1, PICTURE[1])
    ground = np.interp(y, (0, .6, .74, 1), (1, 1, .7, .6))
    soft = np.hanning(241)
    ground = np.convolve(np.pad(ground, 120, mode="edge"), soft / soft.sum(), "valid")[:, None, None]
    logo = drawing(ROOT / "docs/media/logo_dark.svg", 150)
    # Its file has more room on one side.
    left, _, right, _ = logo.getchannel("A").getbbox()
    x = PICTURE[0] // 2 - (left + right) // 2
    corner = Image.new("RGBA", PICTURE, (0, 0, 0, 0))
    light = np.asarray(marks(corner), np.float32)

    def words(y, text, points, ink, weight="Regular"):
        layer = Image.new("RGBA", PICTURE, (0, 0, 0, 0))
        font = ImageFont.truetype(ROOT / f"data/fonts/src/B612-{weight}.ttf", points)
        ImageDraw.Draw(layer).text((PICTURE[0] / 2, y), text, ink, font, "mm")
        return layer

    site, source = words(968, SITE, 50, "#f2f6ef", "Bold"), words(1026, SOURCE, 28, "#aab5ac")
    chance = np.random.default_rng(21)
    for k in range(-len(last), count):
        t = k / FPS
        comes = eased(t, SKY_COMES_S)
        if comes == 0:
            yield last[k + len(last)]
            continue
        # The sun stays in the middle while the picture grows round it.
        near = 1.066 + .012 * (t - SKY_COMES_S[0])
        wide, tall = PICTURE[0] / near, PICTURE[1] / near
        a, b = sun[0] - wide / 2, min(max(sun[1] - 465 / near, 0), sky.height - tall)
        a = min(max(a, 0), sky.width - wide)
        page = np.asarray(sky.resize(PICTURE, Image.LANCZOS, (a, b, a + wide, b + tall)), np.float32) * ground
        page += light * eased(t, SOURCE_S)
        drawing_now = Image.new("RGBA", PICTURE, (0, 0, 0, 0))
        for layer, place, seen in ((logo, (x, 772), eased(t, LOGO_S)), (site, (0, 0), eased(t, SITE_S)),
                                   (source, (0, 0), eased(t, SOURCE_S)), (corner, (0, 0), eased(t, SOURCE_S))):
            if seen > 0:
                part = Image.new("RGBA", PICTURE, (0, 0, 0, 0))
                part.paste(layer, place)
                part.putalpha(part.getchannel("A").point(lambda v, seen=seen: round(v * seen)))
                drawing_now.alpha_composite(part)
        over = np.asarray(drawing_now, np.float32)
        cover = over[..., 3:] / 255
        page = page * (1 - cover) + over[..., :3] * cover
        # A little grain, or the dark sky would show steps.
        page += chance.normal(0, 1.1, page.shape[:2])[..., None].astype(np.float32)
        page *= 1 - eased(t, (count / FPS - CARD_OUT_S, CARD_OUT_S))
        image = Image.fromarray((page.clip(0, 255) + .5).clip(0, 255).astype(np.uint8)).resize(SIZES[size], Image.LANCZOS)
        if comes < 1:
            before = Image.frombytes("RGB", SIZES[size], last[min(k, -1) + len(last)])
            image = Image.blend(before, image, comes)
        yield image.tobytes()


def with_jets(size, look, which, music):
    """The music with what the game was heard at each shot under it."""
    x, at = heard(music), 0
    fade = np.sin(np.linspace(0, np.pi / 2, 480))[:, None] ** 2
    for scene, shot, skip, want in frames(which):
        n = want * SR // FPS
        # The film of the mission has music of its own.
        if scene != "moon":
            first = (SCENES[scene].frame_of(shot)[0] + skip) * SR // FPS
            jet = heard(OUT / size / look / scene / "sound.wav")[first:first + n].copy()
            jet[:480] *= fade[:len(jet)]
            jet[-480:] *= fade[::-1]
            x[at:at + len(jet)] += JETS * jet
        at += n
    return x


def heard(path):
    """A sound at the rate of the music; the game records at another."""
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-ar", str(SR), "-ac", "2", "-f", "s16le", "-"],
                         check=True, capture_output=True).stdout
    return np.frombuffer(raw, "<i2").reshape(-1, 2) / 32_768.0


def frames(which):
    """Scene, shot, first picture in it and how many, in order. A fourth number in CUTS skips beats of the shot."""
    for scene, shot, beats, *skip in CUTS[which]:
        yield scene, shot, round((skip or [0])[0] * BEAT), round(beats * BEAT)


def film_pictures(size, look, which, since=0):
    """Raw pictures of a film from the one numbered `since` on, which must begin a shot."""
    at, shots, each = 0, list(frames(which)), math.prod(SIZES[size]) * 3
    for scene, shot, skip, want in shots:
        first, length = SCENES[scene].frame_of(shot)
        assert skip + want <= length, f"{scene} {shot} has {length} pictures, not {skip + want}"
        if at >= since:
            raw = pictures(size, look, scene, first + skip, want)
            if at + want < sum(s[3] for s in shots):
                yield raw
            else:
                yield from ending(size, look, [raw[i:i + each] for i in range(0, len(raw), each)], CARD_FRAMES[which])
        at += want


def encode(size, pictures_of, out, sound=()):
    encoder = subprocess.Popen(
        [str(a) for a in ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", "{}x{}".format(*SIZES[size]),
                          "-r", FPS, "-i", "-", *sound, "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
                          "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", *THREADS,
                          "-c:v", "libx264", "-crf", 16 if size == "full" else 20, "-preset", "medium" if size == "full" else "veryfast",
                          "-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart", out]], stdin=subprocess.PIPE)
    for raw in pictures_of:
        encoder.stdin.write(raw)
    encoder.stdin.close()
    if encoder.wait():
        sys.exit("ffmpeg could not write the film")


def film_path(size, look, which):
    if size == "full":
        return OUT / {"trailer": "trailer-1.0.mp4", "reddit": "reddit.mp4"}[which]
    return OUT / (f"draft-{look}.mp4" if which == "trailer" else f"draft-{which}-{look}.mp4")


def cut(size, look, which):
    seconds = (sum(want for *_, want in frames(which)) + CARD_FRAMES[which]) / FPS
    music = OUT / f"music-{which}.wav"
    subprocess.run([sys.executable, ROOT / "scripts/film_music.py", which, music], check=True)
    write_wav(music, master(with_jets(size, look, which, music), .74))
    film = film_path(size, look, which)
    encode(size, film_pictures(size, look, which), film, ["-i", music, "-t", seconds])
    print(film, seconds, "s")


def new_end(size, look, which):
    """Draws the end of a finished film again, from the last cut with a keyframe on; the rest and the sound are copied."""
    film = film_path(size, look, which)
    starts = np.cumsum([0] + [want for *_, want in frames(which)][:-1])
    packets = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "packet=pts_time,flags", "-of",
                              "csv=p=0", film], check=True, capture_output=True, text=True).stdout.split()
    keys = {round(float(p.split(",")[0]) * FPS) for p in packets if "K" in p}
    since = max(int(k) for k in starts if int(k) in keys)
    head, tail = OUT / "end-head.ts", OUT / "end-tail.ts"
    ffmpeg("-i", film, "-map", "0:v", "-c", "copy", "-frames:v", since, head)
    encode(size, film_pictures(size, look, which, since), OUT / "end-tail.mp4")
    ffmpeg("-i", OUT / "end-tail.mp4", "-c", "copy", tail)
    (OUT / "end.txt").write_text(f"file '{head}'\nfile '{tail}'\n")
    joined = OUT / "end-joined.mp4"
    ffmpeg("-f", "concat", "-safe", 0, "-i", OUT / "end.txt", "-i", film, "-map", "0:v", "-map", "1:a", "-c", "copy",
           "-movflags", "+faststart", joined)
    joined.replace(film)
    for rest in (head, tail, OUT / "end-tail.mp4", OUT / "end.txt"):
        rest.unlink()
    print(film, "new from", since / FPS, "s on")


def strip(shots, across, path):
    """Small pictures beside each other, each with its words."""
    wide, high, gap = 320, 180, 16
    page = Image.new("RGB", (across * wide, -(-len(shots) // across) * (high + gap)), "white")
    draw = ImageDraw.Draw(page)
    for k, (words, image) in enumerate(shots):
        x, y = k % across * wide, k // across * (high + gap)
        page.paste(image.resize((wide - 4, high - 2)), (x + 2, y + 1))
        draw.text((x + 6, y + high), words, "black")
    page.save(path, quality=88)


def sheet(size, look, which):
    """The middle of each shot of a film, with its time."""
    at, shots = 0, []
    for scene, shot, skip, want in frames(which):
        middle = SCENES[scene].frame_of(shot)[0] + skip + want // 2
        shots.append((f"{at / FPS:.1f} s {scene} {shot}", picture(size, look, scene, middle)))
        at += want
    strip(shots, 6, OUT / f"{size}-{look}-{which}-sheet.jpg")


def rushes(size, look, names):
    """Each scene as strips, four pictures a second."""
    for name in names:
        shots = []
        for shot, *_ in SCENES[name].shots:
            first, length = SCENES[name].frame_of(shot)
            shots += [(f"{name} {shot} {k}", picture(size, look, name, first + k)) for k in range(min(3, length - 1), length, 7)]
        strip(shots, 6, OUT / f"{size}-{look}-{name}.jpg")


def main():
    args = sys.argv[1:]
    whole = args == ["all"]
    if whole:
        args = ["full", FINAL]
    act = args.pop(0) if args and args[0] in ("cut", "sheet", "rushes", "end") else "record"
    if len(args) < 2 or args[0] not in SIZES or args[1] not in LOOKS:
        sys.exit(__doc__)
    size, look, names = args[0], args[1], args[2:] or list(SCENES)
    if unknown := [n for n in names if n not in SCENES]:
        sys.exit(f"unknown scene: {', '.join(unknown)}")
    if act == "rushes":
        return rushes(size, look, names)
    if act == "record":
        OUT.mkdir(parents=True, exist_ok=True)
        for name in names:
            record(size, look, name)
            print(name, flush=True)
    if act in ("cut", "sheet", "end") or whole:
        for which in CUTS:
            {"sheet": sheet, "end": new_end}.get(act, cut)(size, look, which)


if __name__ == "__main__":
    main()
