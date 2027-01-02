#!/usr/bin/env python3
"""Builds the F-16C Block 50 cockpit from scratch (headless Blender 5.x).

All geometry, labels and textures are original and made by this script.

Positions are relative to the pilot's eye: r = right, f = forward, u = up, in
metres. Panel contents are in millimetres in the panel's own frame.

Sources: the panel arrangement, switch names and lamp legends follow public
descriptions of the F-16C Block 50 cockpit. Vision limits (15 deg over the nose,
40 deg over the side) and the 30 deg seat recline are published figures.
ESTIMATED: every individual panel size and position, all colours, and label
sizes, which are drawn larger than the real ones so that they can be read at
1280x720. The fuel gauge shows the total with one needle.

Usage:
  blender --background --python tools/blender/cockpit_f16c.py -- \
      --out-dir assets/prepared/f16c --tier both [--preview]
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import time
from pathlib import Path

import bpy
import numpy as np
from mathutils import Matrix

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cockpit_controls as ctl
import cockpit_kit as kit
import preprocess_aircraft as pa
from cockpit_kit import (MM, Part, Surface, box, cover, extrude, frame, grid, lathe, loft, polygon, rect, rotate,
                         round_rect, smooth_path, superellipse, translate, tube)

EYE = (0.0, -0.04, 0.92)
# Pilot frame (r, f, u) to Blender world (+X port, -Y forward, +Z up).
TO_BLENDER = np.array([[-1, 0, 0, EYE[0]], [0, -1, 0, EYE[1]], [0, 0, 1, EYE[2]], [0, 0, 0, 1]], float)

WHITE = (214, 218, 214, 255)
DIM = (150, 156, 154, 255)
BLACK = (14, 15, 16, 255)
FACE = (17, 18, 20, 255)
GREEN = (70, 190, 90, 255)
YELLOW = (226, 178, 32, 255)
RED = (196, 34, 26, 255)

SURFACES = {
    # Dark gull grey panel paint, close to FS 36231.
    "grey": Surface((0.120, 0.134, 0.142), 0.58, 0.0, wear=0.55, grain=0.10, grain_mm=1.6),
    # Light grey paint of the panel of the Tejas.
    "pale": Surface((0.40, 0.40, 0.37), 0.55, 0.0, wear=0.35, wear_color=(0.20, 0.20, 0.19), grain=0.08, grain_mm=1.6),
    "wall": Surface((0.150, 0.164, 0.170), 0.70, 0.0, wear=0.35, grain=0.16, grain_mm=2.4, mottle=0.12),
    "black": Surface((0.020, 0.021, 0.023), 0.46, 0.0, wear=0.60, wear_color=(0.20, 0.20, 0.19), grain=0.08),
    "rubber": Surface((0.017, 0.017, 0.018), 0.74, 0.0, grain=0.12, grain_mm=1.2),
    "knob": Surface((0.026, 0.027, 0.029), 0.50, 0.0, wear=0.30, wear_color=(0.13, 0.13, 0.13)),
    "coaming": Surface((0.022, 0.022, 0.021), 0.92, 0.0, grain=0.34, grain_mm=1.8, mottle=0.14),
    "metal": Surface((0.44, 0.44, 0.42), 0.34, 0.9, mottle=0.10),
    "steel": Surface((0.16, 0.165, 0.17), 0.42, 0.8, wear=0.5, mottle=0.12),
    "fabric": Surface((0.070, 0.078, 0.056), 0.94, 0.0, weave=0.16, grain=0.14, grain_mm=3.0, mottle=0.16),
    "strap": Surface((0.120, 0.118, 0.092), 0.86, 0.0, weave=0.30, mottle=0.10),
    "tub": Surface((0.050, 0.056, 0.058), 0.80, 0.0, wear=0.30, grain=0.12, mottle=0.20),
    "hazard": Surface((0.62, 0.42, 0.02), 0.55, 0.0, stripes=(16.0, (0.016, 0.016, 0.016)), mottle=0.06),
    "yellow": Surface((0.62, 0.42, 0.02), 0.52, 0.0, wear=0.2, wear_color=(0.2, 0.18, 0.12)),
    "red": Surface((0.42, 0.020, 0.014), 0.44, 0.0, wear=0.2, wear_color=(0.5, 0.2, 0.16)),
    "white": Surface((0.68, 0.70, 0.66), 0.50, 0.0, mottle=0.03),
    "face": Surface((0.012, 0.012, 0.013), 0.62, 0.0, mottle=0.04),
}

# Dial needles: name -> (degrees clockwise from the top at zero reading, reach mm).
# The renderer (`cockpit_dials.rs`) turns each needle from its 12 o'clock rest pose.
LIVE_COLS, LIVE_ROWS = 8, 8


class Panel:
    """A plate with its own decal area; items are placed in its millimetres."""

    def __init__(self, c: "Cockpit", m: np.ndarray, w: float, h: float):
        self.c, self.b, self.m, self.w, self.h = c, c.b, TO_BLENDER @ m, w, h
        self.d = c.b.sheet.area(w, h)

    def at(self, x, y, z, turn=0.0) -> np.ndarray:
        return self.m @ translate(x * MM, y * MM, z * MM) @ rotate("Z", turn)

    def put(self, part: Part, x=0.0, y=0.0, z=0.0, turn=0.0, node="cockpit_tub", key=None, decal=False,
            density=1.0, atlas="panel") -> None:
        fn = None
        if decal:
            c, s = math.cos(math.radians(turn)), math.sin(math.radians(turn))

            def fn(p, n):
                return self.d.uv(x + p[0] * c - p[1] * s, y + p[0] * s + p[1] * c) if n[2] > 0.6 else None

        self.b.add(part, self.at(x, y, z, turn), node, atlas, key, density, fn)

    def sub(self, x, y, w, h, title="", z=0.0, mat="grey", screws=True) -> "Sub":
        s = Sub(self, x, y, w, h, z, title)
        self.put(extrude(round_rect(w - 1.4, h - 1.4, 2.5, 2), 3.2, mat, 0.8), x, y, z, decal=True)
        if title:
            s.line_title(title)
        if screws:
            for sx in (-1, 1):
                for sy in (-1, 1):
                    s.screw(sx * (w / 2 - 5.5), sy * (h / 2 - 5.5))
        return s


class Sub:
    """One bolted-on control panel; the origin is its centre."""

    Z = 3.2

    def __init__(self, p: Panel, x, y, w, h, z=0.0, title=""):
        self.p, self.x, self.y, self.w, self.h, self.z = p, x, y, w, h, z + self.Z
        self.title = title.capitalize() or "Panel"
        self.hi = p.b.high

    def text(self, x, y, s, size=3.6, fill=WHITE, anchor="mm"):
        self.p.d.text(self.x + x, self.y + y, s, size, fill, anchor)

    def line_title(self, title):
        y = self.h / 2 - 5.4
        self.text(0, y, title, 4.0)
        half = len(title) * 1.75 + 3
        for s in (-1, 1):
            self.p.d.line([(self.x + s * half, self.y + y), (self.x + s * (self.w / 2 - 11), self.y + y)], DIM, 0.4)

    def put(self, part, x, y, z=0.0, turn=0.0, **kw):
        self.p.put(part, self.x + x, self.y + y, self.z + z, turn, **kw)

    def screw(self, x, y):
        self.p.d.disc(self.x + x, self.y + y, 2.6, (92, 95, 96, 255), (30, 32, 33, 255), 0.5)
        self.p.d.line([(self.x + x - 1.7, self.y + y - 1.0), (self.x + x + 1.7, self.y + y + 1.0)], (24, 25, 26, 255), 0.7)
        if self.hi:
            self.put(lathe([(2.9, 0), (2.7, 0.9), (0, 1.1)], 8, "steel"), x, y, decal=True)

    # ---- controls. A name carries the id behind an `@`: `PARK@parking_brake`.
    def moving(self, control: ctl.Control, x, y, z, *parts) -> None:
        """Puts the parts of a control in its own node, whose origin is at
        (x, y, z). A part is (part, matrix in the node, key, density, mm that it
        is lifted off the panel while the light is baked)."""
        m = self.p.at(self.x + x, self.y + y, self.z + z)
        self.p.b.pivots[control.node] = m
        for part, mm, key, density, lift in parts:
            baked = m @ translate(0, 0, lift * MM) @ mm if lift else None
            self.p.b.add(part, m @ mm, control.node, "panel", key, density, bake_m=baked)

    def bat(self, control: ctl.Control, x, y, z, rest, tip="metal", length=18.0) -> None:
        """The lever of a bat switch, leaning as far as `rest` says."""
        k = length / 18.0
        prof = [(1.5, 0), (2.0, 8), (2.9, 14), (2.5, 17), (0, 18)] if self.hi else [(1.6, 0), (2.8, 15), (0, 18)]
        lever = lathe([(r, h * k) for r, h in prof], self.p.b.seg(8, 5), tip)
        self.moving(control, x, y, z, (lever, rotate("X", -ctl.BAT_DEG * rest), f"bat{length}{tip}", 0.8, 45))

    def nut(self, x, y):
        self.put(lathe([(5.2, 0), (5.2, 1.6), (3.4, 1.8), (3.2, 4.0), (0, 4.4)], self.p.b.seg(6, 5), "metal"), x, y, key="nut", density=0.8)

    def toggle(self, x, y, name="", up="", down="", pos=1, red=False, label="", spring=False, stops=None):
        """Bat switch. `pos` is 1 up, 0 centre, -1 down, unless its id or `stops` say where it rests."""
        name, ident = ctl.split_id(name)
        if name:
            self.text(x, y + 14.5, name, 3.4)
        if up:
            self.text(x + 6.5, y + 7.0, up, 2.7, DIM, "lm")
        if down:
            self.text(x + 6.5, y - 7.0, down, 2.7, DIM, "lm")
        self.nut(x, y)
        stops = ctl.bat_stops(ident, pos, up, down, stops)
        control = self.p.c.controls.add(ident, label or name or f"{self.title} switch", "Toggle", ctl.RIGHT,
                                        ctl.bat_angles(stops), 0.013, spring)
        self.bat(control, x, y, 3.0, stops[0][1], "red" if red else "metal")

    def guarded(self, x, y, name="", mat="red", up="", down="", pos=1):
        """Short bat switch under a hinged cover."""
        name, ident = ctl.split_id(name)
        if name:
            self.text(x, y + 16.5, name, 3.4)
        self.put(box(15, 5, 7, "black", 0.6), x, y + 10, key="hinge", density=0.7)
        controls = self.p.c.controls
        label = name or f"{self.title} switch"
        guard = controls.add(f"{ident}_guard", f"{label} guard", "Guard", ctl.RIGHT,
                             [("closed", 0.0), ("open", math.radians(-self.GUARD_DEG))], 0.016)
        stops = ctl.bat_stops(ident, pos, up, down)
        control = controls.add(ident, label, "Toggle", ctl.RIGHT, ctl.bat_angles(stops), 0.011, guard=guard.id)
        self.nut(x, y - 2)
        self.bat(control, x, y - 2, 3.0, stops[0][1], length=9.5)
        # Hinge pin at y + 10.5, 5 mm above the panel. While the light is baked the
        # cover floats, its inside turned as when open.
        side = [(-23.5, -4), (0.5, -4), (0.5, 3), (-5.5, 9), (-19.5, 9), (-23.5, 4)]
        outside, inside = cover(side, 13, 1.2, mat, 0.9 if self.hi else 0.0)
        self.moving(guard, x, y + 10.5, 5.0, (outside, np.eye(4), f"guard{mat}", 0.8, 60))
        m = self.p.b.pivots[guard.node]
        self.p.b.add(inside, m, guard.node, "panel", f"guardin{mat}", 0.5,
                     bake_m=m @ translate(0, 0, 60 * MM) @ rotate("X", -self.GUARD_DEG))

    GUARD_DEG = 105.0

    def knob(self, x, y, r=8.0, h=12.0, name="", ticks=None, below=False, flutes=True, label="", centre=False):
        """Rotary knob with a pointer line and an optional scale. With names for
        more than two `ticks` it clicks into those, else it turns freely; one with
        a `centre` rests there and turns either way."""
        name, ident = ctl.split_id(name)
        if name:
            self.text(x, y + (-(r + 8.5) if below else r + 8.5), name, 3.3)
        n = max(2, len(ticks) if ticks else 7)
        for i in range(n):
            a = math.radians(-135 + 270 * i / (n - 1))
            sn, cs = math.sin(a), math.cos(a)
            self.p.d.line([(self.x + x + sn * (r + 2.2), self.y + y + cs * (r + 2.2)),
                           (self.x + x + sn * (r + 4.2), self.y + y + cs * (r + 4.2))], WHITE, 0.5)
            if ticks and ticks[i]:
                self.text(x + sn * (r + 8.0), y + cs * (r + 6.6), ticks[i], 2.5, DIM)
        segs = self.p.b.seg(18, 8)
        prof = [(r * 1.18, 0), (r * 1.18, 1.8), (r, 2.4), (r * 0.92, h - 1.2), (r * 0.80, h), (0, h)]
        if not self.hi:
            prof = [(r * 1.1, 0), (r * 0.92, h - 1.0), (r * 0.8, h), (0, h)]
        kind, rest, span = "Knob", -135.0, math.radians(ctl.KNOB_DEG)
        named = [(t.lower(), span * i / (n - 1)) for i, t in enumerate(ticks or ()) if t]
        if ident == "lights_exterior":
            # A rotary switch: a quarter turn from the end of its scale.
            kind, stops = "Toggle", [("off", 0.0), ("on", math.radians(90.0))]
        elif centre:
            kind, rest = "Toggle", 0.0
            stops = [("centre", 0.0), ("left", -span / 2), ("right", span / 2)]
        else:
            stops = named if len(named) > 1 else [("min", 0.0), ("max", span)]
        control = self.p.c.controls.add(ident, label or name or f"{self.title} knob", kind, ctl.INTO, stops, r * MM + 0.004)
        turned = rotate("Z", -rest)
        self.moving(control, x, y, 0.0,
                    (lathe(prof, segs, "knob", 35, 0.07 if (flutes and self.hi) else 0.0), turned, f"knob{r}{h}", 0.9, 0),
                    (box(1.3, r * 0.9, 0.7, "white").moved(0, r * 0.45, h - 0.3), turned, f"mark{r}{h}", 0.6, 0))

    def button(self, x, y, w=9.0, h=9.0, label="", mat="knob", d=5.0, name="", size=3.2, moves=True, z=0.0, key=None, what="", latched=False):
        """Push button; one that never `moves` is a small lamp housing."""
        name, ident = ctl.split_id(name)
        label, own = ctl.split_id(label)
        ident = ident or own
        if name:
            self.text(x, y + h / 2 + 4.6, name, 3.2)
        if label:
            self.text(x, y, label, size)
        node = "cockpit_tub"
        if moves:
            travel = min(2.0, 0.45 * d) * MM
            control = self.p.c.controls.add(ident, what or name or label or f"{self.title} button", "Button", ctl.INTO,
                                            [("out", 0.0), ("in", travel)], max(w, h) / 2 * MM + 0.002,
                                            spring_back=not latched)
            node = control.node
            self.p.b.pivots[node] = self.p.at(self.x + x, self.y + y, self.z + z)
        self.put(extrude(round_rect(w, h, min(1.2, 0.2 * h), self.p.b.seg(2, 1)), d, mat, min(0.9, 0.2 * d)), x, y, z, decal=bool(label),
                 key=None if label else key or f"btn{w}{h}{d}{mat}", node=node)

    def rocker(self, x, y, w, h, d, what, z=0.0, chamfer=1.4):
        """Rocking switch that springs back to its middle."""
        what, ident = ctl.split_id(what)
        control = self.p.c.controls.add(ident, what, "Toggle", ctl.RIGHT,
                                        ctl.bat_angles((("middle", 0), ("up", 1), ("down", -1)), 7.0),
                                        max(w, h) / 2 * MM + 0.002, spring_back=True)
        self.moving(control, x, y, z, (box(w, h, d, "knob", chamfer), np.eye(4), f"rock{w}{h}{d}", 1.0, 0))

    def lever(self, x, y, mat, name, up, down, pos=1):
        """Short handle in a slot, leaning towards one of its ends."""
        self.put(box(9, 40, 1.6, "black", 0.5), x, y, key="levslot")
        name, ident = ctl.split_id(name)
        stops = ctl.bat_stops(ident, pos, up, down)
        control = self.p.c.controls.add(ident, name, "Lever", ctl.RIGHT, ctl.bat_angles(stops, 14.0), 0.015)
        self.moving(control, x, y, 1.0, (box(8, 14, 20, mat, 2.0), rotate("X", -14.0 * pos), f"lever{mat}", 1.0, 45))

    def cutoff(self, x, y, ident, label):
        """Latch behind the throttle: aft shuts off the fuel, forward is idle."""
        self.put(box(7.4, 28, 1.6, "black", 0.5), x, y, key="cutslot")
        tilt = 20.0
        control = self.p.c.controls.add(ident, label, "Lever", ctl.RIGHT,
                                        ctl.bat_angles((("cut off", -1), ("idle", 1)), tilt), 0.012)
        rings = [[(a, b, z) for a, b in superellipse(rx, ry, self.p.b.seg(12, 6), 3.0)]
                 for z, rx, ry in ((0, 2.0, 2.6), (15, 2.2, 3.0), (20, 3.0, 5.2), (24, 2.8, 5.0), (25, 2.0, 4.0))]
        self.moving(control, x, y, -5.0, (loft(rings, "yellow", (False, True)), rotate("X", tilt), "cutoff", 0.9, 45))

    def lamp_button(self, x, y, cell, w, h, name):
        """Push button with a live lamp as its face."""
        self.button(x, y, w + 2.4, h + 2.4, mat="black", d=3.2, what=name.partition("@")[0], name="@" + name.partition("@")[2])
        self.p.c.live(self.p.at(self.x + x, self.y + y, self.z + 3.45), w, h, cell)

    def lamp(self, x, y, cell, w=20.0, h=10.0, frame_=True):
        if frame_:
            self.put(box(w + 2.4, h + 2.4, 2.2, "black", 0.5), x, y, key=f"lamp{w}{h}", density=0.5)
        self.p.c.live(self.p.at(self.x + x, self.y + y, self.z + 2.45), w, h, cell)

    def digits(self, x, y, cell, w, h, span=1, lift=0.0):
        self.put(box(w + 4, h + 3.4, 2.0, "black", 0.8), x, y, lift, density=0.5)
        self.p.c.live(self.p.at(self.x + x, self.y + y, self.z + 2.2 + lift), w, h, cell, span)

    def gauge(self, x, y, d, square=True):
        """Instrument case and bezel ring; returns the face radius."""
        r = d / 2
        self.p.d.disc(self.x + x, self.y + y, r - 2.0, FACE)
        n = self.p.b.seg(28, 14)
        if square:
            self.put(extrude(round_rect(d + 3, d + 3, d * 0.16, self.p.b.seg(4, 2)), 2.2, "black", 0.8), x, y, density=0.8)
            if self.hi:
                for sx in (-1, 1):
                    for sy in (-1, 1):
                        q = d * 0.44
                        self.put(lathe([(2.0, 0), (1.8, 0.7), (0, 0.8)], 6, "steel"), x + sx * q, y + sy * q, 2.2, key="gscrew", density=0.6)
        ring = [(r, 2.0), (r - 0.4, 5.6), (r - 1.6, 6.0), (r - 3.2, 2.9)] if self.hi else [(r, 2.0), (r - 1.2, 5.6), (r - 3.0, 2.7)]
        self.put(lathe(ring, n, "black"), x, y, key=f"ring{d}", density=0.8)
        self.put(polygon([(math.cos(2 * math.pi * i / n) * (r - 2.6), math.sin(2 * math.pi * i / n) * (r - 2.6)) for i in range(n)],
                         2.8, "face"), x, y, decal=True, density=1.5)
        return r - 3.4

    def dial(self, x, y, d, lo, hi, labels, minor, title="", unit="", size=None, bands=()):
        """Round dial with labels spread evenly from `lo` to `hi` degrees."""
        r = self.gauge(x, y, d)
        a, cx, cy = self.p.d, self.x + x, self.y + y
        for b0, b1, col in bands:
            a.arc(cx, cy, r, b0, b1, col, 1.6)
        n = (len(labels) - 1) * minor
        for i in range(n + 1):
            ang = math.radians(lo + (hi - lo) * i / n)
            major = i % minor == 0
            r1 = r - (d * 0.085 if major else d * 0.05)
            a.line([(cx + math.sin(ang) * r, cy + math.cos(ang) * r), (cx + math.sin(ang) * r1, cy + math.cos(ang) * r1)],
                   WHITE, 0.75 if major else 0.4)
            if major and labels[i // minor]:
                rt = r - d * 0.165
                a.text(cx + math.sin(ang) * rt, cy + math.cos(ang) * rt, labels[i // minor], size or d * 0.085)
        if title:
            a.text(cx, cy + d * 0.115, title, d * 0.062, DIM)
        if unit:
            a.text(cx, cy - d * 0.335, unit, d * 0.050, DIM)

    def needle(self, x, y, name, reach, tail=0.25, z=3.4, width=2.2, mat="white", angle=0.0):
        """Tapered needle. A `needle_*` name makes it a live node; otherwise it is fixed."""
        w = width / 2
        shape = [(-w, -reach * tail), (w, -reach * tail), (w, reach * 0.62), (0, reach), (-w, reach * 0.62)]
        part = extrude(shape, 0.8, mat)
        hub = lathe([(width * 1.25, 0), (width * 1.1, 1.6), (0, 1.9)], self.p.b.seg(10, 6), "black")
        node = name or "cockpit_tub"
        if name:
            self.p.b.pivots[name] = self.p.at(self.x + x, self.y + y, self.z + z)
        self.put(part, x, y, z, turn=-angle, node=node, density=0.8)
        self.put(hub, x, y, z, node=node, key=f"hub{width}", density=0.6)

    def off_flag(self, x, y):
        """Red-striped power-off flag: this reading is not simulated."""
        self.p.d.rect(self.x + x, self.y + y, 11, 5, (170, 34, 26, 255))
        self.text(x, y, "OFF", 3.0)


class Cockpit:
    def __init__(self, high: bool, atlas_px):
        self.b = kit.Builder(high, atlas_px)
        self.controls = ctl.Registry()
        self.high = high
        self.live_quads = []
        self.plain = {}
        # False for a jet whose helmet shows what others have on the HUD.
        self.hud_glass = True
        # True for a cabin with a roof, where most light comes off the walls.
        self.roofed = False

    def live(self, m, w, h, cell, span=1):
        """Quad showing `cell` of the live lamp and counter texture."""
        c, r = cell % LIVE_COLS, cell // LIVE_COLS
        u0, u1 = c / LIVE_COLS, (c + span) / LIVE_COLS
        v1, v0 = 1.0 - r / LIVE_ROWS, 1.0 - (r + 1) / LIVE_ROWS
        pts = [m @ np.array([sx * w / 2 * MM, sy * h / 2 * MM, 0, 1]) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        self.live_quads.append(([p[:3] for p in pts], [(u0, v0), (u1, v0), (u1, v1), (u0, v1)]))

    def s(self, part: Part, m=None, node="cockpit_tub", key=None, density=1.0, atlas="tub"):
        """Adds a structure part given in pilot-frame millimetres."""
        self.b.add(part, TO_BLENDER @ (np.eye(4) if m is None else m), node, atlas, key, density)

    def seg(self, a, b):
        return self.b.seg(a, b)


# --------------------------------------------------------------------------
# Structure
# --------------------------------------------------------------------------
def rail_r(f: float) -> float:
    """Half width of the canopy sill at forward distance `f` (m)."""
    return 0.418 if f <= 0.1 else 0.418 * math.sqrt(max(0.0, 1.0 - ((f - 0.1) / 1.22) ** 2.3))


def rail_u(f: float) -> float:
    return -0.262 - 0.022 * max(0.0, min(1.0, (f - 0.2) / 1.0))


def canopy_top(f: float) -> float:
    if f <= 0.0:
        return 0.235 - 0.10 * (min(-f, 0.75) / 0.75) ** 2
    return -0.284 + 0.519 * math.sqrt(max(0.0, 1.0 - (f / 1.32) ** 2.0))


def sill_shift(f: float):
    """How far the sill of another jet lies from this one's: outwards and up."""
    return 0.0, 0.0


def wall_profile(f: float):
    """Section of a side wall, from the console up to the sill."""
    return [(0.425, -0.560), (0.446, -0.470), (0.446, -0.370), (0.428, -0.300), (0.405, -0.278)]


# Where the glare shield ends under the windscreen.
DECK_END = 1.30
# How far its underside stays inside the sill.
UNDER_INSET = 0.012


def deck_u(r: float, f: float) -> float:
    """Top of the glare shield."""
    centre = -0.155 - 0.095 * max(0.0, (f - 0.5) / 0.8) ** 1.3
    edge = min(centre, rail_u(f) - 0.004)
    s = min(1.0, abs(r) / max(rail_r(f) - 0.018, 1e-3))
    return centre + (edge - centre) * s**4


def glare_shield(c: Cockpit) -> None:
    rows, cols = c.seg(14, 7), c.seg(28, 12)
    top = []
    for i in range(rows + 1):
        f = 0.500 + (DECK_END - 0.500) * (i / rows)
        half = max(rail_r(f) - 0.018, 0.006)
        top.append([(1e3 * half * s, 1e3 * f, 1e3 * deck_u(half * s, f)) for s in np.linspace(-1, 1, cols + 1)])
    c.s(grid(top, "coaming").facing((0, 500, 900)), density=0.55)
    # Rolled, padded lip and underside, open in the middle for the HUD and ICP.
    for side in (-1, 1):
        rs = np.linspace(0.082, rail_r(0.5) - 0.012, c.seg(14, 7))
        path = [(1e3 * side * r, 497, 1e3 * deck_u(r, 0.5) - 8.5) for r in rs]
        c.s(tube(path, 9.0, c.seg(10, 6), "coaming"), density=0.9)
        rs = np.linspace(0.082, rail_r(0.5) - UNDER_INSET, c.seg(14, 7))
        under = [[(1e3 * side * r, f, 1e3 * deck_u(r, 0.5) - 15 - (f - 500) * 0.10) for r in rs] for f in (500, 640)]
        c.s(grid(under, "tub").facing((0, 300, -900)), density=0.3)
        # Stitch line where the cover is folded over the lip.
        if c.high:
            for r in np.linspace(0.095, 0.36, 34):
                m = translate(side * r, 0.512, deck_u(r, 0.512)) @ rotate("Z", 90)
                c.s(box(3.6, 0.9, 0.7, "strap"), m, key="stitch", density=0.4)
    # Block under the middle of the deck, behind the up-front controls.
    c.s(box(190, 120, 40, "black", 2), translate(0, 0.606, -0.181), density=0.5)
    # Sunlight sensor and defog slot in front of the HUD.
    c.s(box(210, 14, 3, "black", 1.0), translate(0, 1.02, deck_u(0, 1.02) - 0.001), density=0.5)


def hud(c: Cockpit, indexers=((-1, (9, 10, 11)), (1, (12, 13, 14)))) -> None:
    n = c.seg(1, 0)
    # Body: wide projector housing with a rounded lens, sunk into the deck.
    c.s(extrude(round_rect(176, 300, 10, c.seg(4, 2)), 74, "black", 4), translate(0, 0.690, -0.212))
    c.s(extrude(round_rect(150, 120, 14, c.seg(5, 2)), 7, "steel", 2), translate(0, 0.640, -0.139))
    c.s(extrude(round_rect(128, 98, 30, c.seg(6, 3)), 1.2, "face"), translate(0, 0.640, -0.1318))
    # Side arms hold the two combiner plates.
    for side in (-1, 1):
        arm = [(-52, -16), (40, -16), (50, 6), (6, 196), (-18, 208), (-30, 200), (-32, 60)]
        part = extrude(arm, 5.0, "black", 1.0)
        m = frame((side * 0.1015 - 0.0025, 0.602, -0.142), (0, 1, 0), (0, 0, 1)) if side > 0 else \
            frame((side * 0.1015 + 0.0025, 0.602, -0.142), (0, 1, 0), (0, 0, 1)) @ translate(0, 0, -0.005)
        c.s(part, m, density=0.9)
        back = extrude(arm, 5.0, "black", 1.0).xform(rotate("X", 180) @ np.diag([1, -1, 1, 1]))
        c.s(back.flip().outward(), m, density=0.6)
        for k in range(3 if c.high else 0):
            c.s(lathe([(4, 0), (3.6, 2), (0, 2.4)], 8, "steel"),
                frame((side * 0.0985, 0.585 + 0.012 * k, -0.130 + 0.055 * k), (0, side, 0), (0, 0, 1)), key="hudscrew")
    c.s(tube([(-101, 606, 60), (101, 606, 60)], 3.2, c.seg(8, 5), "black"), density=0.6)
    c.s(tube([(-101, 566, -134), (101, 566, -134)], 3.0, c.seg(8, 5), "black"), density=0.6)
    # Warm-coated film edge along the bottom of the glass.
    c.s(box(188, 4, 2, "steel"), frame((0, 0.571, -0.128), (1, 0, 0), (0, 0.18, 1)), density=0.6)
    # Indexers: AOA on the left, refuel/nosewheel on the right.
    for side, cells in indexers:
        p = Panel(c, frame((side * 0.128, 0.530, -0.112), (1, 0, 0), (0, 0.10, 1)), 26, 66)
        p.put(extrude(round_rect(26, 66, 4, c.seg(3, 1)), 24, "black", 1.6), 0, 0, -24)
        s = Sub(p, 0, 0, 26, 66, -3.2)
        for i, cell in enumerate(cells):
            s.lamp(0, 20 - 20 * i, cell, 19, 15, False)
        c.s(box(10, 10, 40, "black"), translate(side * 0.128, 0.542, -0.178), key="idxpost", density=0.5)


def eyebrows(c: Cockpit, armed=True) -> None:
    for side in (-1, 1):
        r = side * 0.212
        tilt = side * 5.0
        m = frame((r, 0.4885, deck_u(0.212, 0.5) - 0.0125), (math.cos(math.radians(tilt)), 0, -math.sin(math.radians(tilt))), (0, 0.16, 1))
        p = Panel(c, m, 130, 24)
        p.put(extrude(round_rect(130, 24, 4, c.seg(3, 1)), 9, "black", 1.4), 0, 0, -9)
        s = Sub(p, 0, 0, 130, 24, -3.2)
        if side < 0:
            s.lamp_button(44, 0, 0, 30, 15, "MASTER CAUTION@caution_reset")
            s.button(12, 0, 15, 13, "F-ACK@fault_ack", size=3.4)
            s.button(-9, 0, 15, 13, "IFF\nIDENT@iff_ident", size=3.0)
            if armed:
                s.lamp(-40, 0, 60, 26, 13)
        else:
            for i, cell in enumerate((1, 2, 3, 4, 6)):
                s.lamp(-51 + 25.5 * i, 0, cell, 22, 13)


def icp(c: Cockpit) -> None:
    p = Panel(c, frame((0, 0.505, -0.212), (1, 0, 0), (0, 0.34, 0.94)), 156, 104)
    p.put(extrude(round_rect(156, 104, 7, c.seg(4, 2)), 46, "black", 2.0), 0, 0, -46, decal=True)
    s = Sub(p, 0, 0, 156, 104, -3.2, "Up-front control")
    keys = [("1", "T-ILS"), ("2", "ALOW"), ("3", ""), ("4", "STPT"), ("5", "CRUS"), ("6", "TIME"), ("7", "MARK"), ("8", "FIX"), ("9", "A-CAL")]
    for i, (n, lab) in enumerate(keys):
        x, y = -36 + 22 * (i % 3), 15 - 18.5 * (i // 3)
        s.button(x, y, 19, 15.5, (f"{n}\n{lab}" if lab else n) + f"@key_{n}", d=6, size=3.9)
    for i, lab in enumerate(("COM1@ufc_com_1", "COM2@ufc_com_2", "IFF@ufc_iff", "LIST@ufc_list")):
        s.button(-48 + 19 * i, 38, 16.5, 11, lab, d=5, size=3.4)
    s.button(37, 38, 16.5, 11, "A-A@weapon_mode", d=5, size=3.8)
    s.button(56, 38, 16.5, 11, "A-G@mode_ground", d=5, size=3.8)
    s.button(31, -22, 19, 15.5, "0\nM-SEL@key_0", d=6, size=3.9)
    s.button(31, -3.5, 19, 15.5, "ENTR@key_enter", d=6, size=3.7)
    s.button(31, 15, 19, 15.5, "RCL@key_recall", d=6, size=3.7)
    for x, lab in ((-66, "SYM@hud_brightness"), (66, "BRT@hud_raster_brightness")):
        s.knob(x, 15, 6.5, 12, lab, label="HUD SYM brightness" if x < 0 else "")
        s.knob(x, -16, 6.5, 12, "RET\nDEPR@hud_reticle" if x < 0 else "CONT@hud_raster_contrast")
    # Data control switch (four-way) and rockers along the bottom.
    dcs = c.controls.add("ufc_data_control", "SEQ / RTN data control", "Toggle", ctl.RIGHT,
                         ctl.bat_angles((("middle", 0), ("up", 1), ("down", -1)), 12.0), 0.010, spring_back=True)
    s.moving(dcs, 52, -42, 0.0, (lathe([(8, 0), (7.5, 5), (4, 7), (4, 11), (0, 12)], c.seg(12, 6), "knob"), np.eye(4), "dcs", 1.0, 0))
    s.text(52, -30, "SEQ", 2.9)
    s.text(38, -42, "RTN", 2.9)
    for x, lab in ((-52, "WX@ufc_weather"), (-28, "FLIR@sensor_level"), (-4, "GAIN@sensor_gain")):
        s.rocker(x, -43, 13, 9, 7, lab, chamfer=1.5)
        s.text(x + 11.5, -43, ctl.split_id(lab)[0], 2.6)


def dial_ball(c: Cockpit, s: Sub, x, y, r) -> None:
    """Attitude ball: poles up and down, so pitch bars are its parallels."""
    a = c.b.sheet.area(2 * math.pi * r, math.pi * r)
    w, h = a.w, a.h
    a.rect(0, h / 4, w, h / 2, (128, 140, 150, 255))
    a.rect(0, -h / 4, w, h / 2, (34, 30, 27, 255))
    a.line([(-w / 2, 0), (w / 2, 0)], (240, 240, 236, 255), 1.4)
    for d in range(-80, 81, 5):
        if d == 0:
            continue
        yy = math.radians(d) * r
        col = (18, 18, 20, 255) if d > 0 else WHITE
        half = 13 if d % 10 == 0 else 6
        for lon in range(-180, 180, 45):
            cx = math.radians(lon) * r
            a.line([(cx - half, yy), (cx + half, yy)], col, 0.7)
            if d % 10 == 0 and d % 20 != 0 or d in (20, 40, -20, -40):
                a.text(cx + half + 5, yy, str(abs(d)), 4.6, col)
    for lon in range(-180, 180, 45):
        cx = math.radians(lon) * r
        a.line([(cx, -h * 0.47), (cx, h * 0.47)], (90, 94, 96, 255), 0.4)
    nu, nv = c.seg(28, 16), c.seg(16, 9)
    part = Part(80)
    ch = part.new_chart()
    lonlat = {}

    def pt(i, j):
        lon, lat = -math.pi + 2 * math.pi * i / nu, -math.pi / 2 + math.pi * j / nv
        q = (r * math.cos(lat) * math.sin(lon), r * math.sin(lat), r * math.cos(lat) * math.cos(lon))
        lonlat.setdefault(tuple(np.round(q, 3)), []).append((lon * r, lat * r))
        return q, (lon * r, lat * r)

    decals = []
    for j in range(nv):
        for i in range(nu):
            q = [pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i, j + 1)]
            for tri in ((q[0], q[1], q[2]), (q[0], q[2], q[3])):
                before = len(part.p)
                part.tri([t[0] for t in tri], [t[1] for t in tri], ch, "face")
                if len(part.p) > before:
                    decals.append([a.uv(*t[1]) for t in tri])
    m = s.p.at(s.x + x, s.y + y, s.z - r + 9.0)
    c.b.pivots["adi_ball"] = m
    c.b.add(part, m, "adi_ball", "panel", None, 0.8)
    c.b.nodes["adi_ball"][-1].decal = np.array(decals)


def drum(c: Cockpit, s: Sub, name, x, y, r, w, marks, deg_per_unit, title) -> None:
    """Vertical tape instrument: a numbered drum behind a slot."""
    a = c.b.sheet.area(w, 2 * math.pi * r)
    a.rect(0, 0, w, a.h, (30, 31, 33, 255))
    for value, label, col in marks:
        yy = math.radians(value * deg_per_unit) * r
        if abs(yy) > a.h / 2 - 2:
            continue
        a.line([(-w / 2, yy), (-w / 2 + (7 if label else 4), yy)], col, 0.9)
        if label:
            a.text(3.0, yy, label, 5.4, col)
    n = c.seg(28, 16)
    ang = np.linspace(-math.pi, math.pi, n + 1)
    part = grid([[(sx * w / 2, r * math.sin(t), r * math.cos(t)) for sx in (-1, 1)] for t in ang], "face", smooth_deg=60)
    part = part.facing((0, 0, 0)).flip()
    decals = []
    for p in part.p:
        ts = [math.atan2(q[1], q[2]) for q in p]
        if max(ts) - min(ts) > math.pi:
            ts = [t if t < 0 else t - 2 * math.pi for t in ts] if np.mean(ts) < 0 else [t if t > 0 else t + 2 * math.pi for t in ts]
        decals.append([a.uv(q[0], t * r) for q, t in zip(p, ts)])
    m = s.p.at(s.x + x, s.y + y, s.z - r + 5.6)
    c.b.pivots[name] = m
    c.b.add(part, m, name, "panel", None, 0.9)
    c.b.nodes[name][-1].decal = np.array(decals)
    # Case with a slot, index bar and title.
    hh = 78
    for sx in (-1, 1):
        s.put(box(4.5, hh, 7.5, "black", 1.0), x + sx * (w / 2 + 2.4), y, key="tapeside")
        s.put(box(w + 9, 9, 7.5, "black", 1.0), x, y + sx * (hh / 2 - 2), decal=True)
    s.text(x, y + hh / 2 - 2, title, 3.3)
    s.put(box(w, 1.0, 0.6, "yellow"), x, y, 6.6, key=f"tapebar{w}")


# Right half of the plate behind the main panel, from the bottom up, in the plane of the panel.
BACKING = [(470, -350), (470, -84), (400, -52), (300, -18), (120, 4)]


def panel_base(c: Cockpit):
    """The bare main panel; also returns the maker of frames in its plane."""
    # Panel top centre at f=0.62, u=-0.20, leaning 14 deg.
    up = np.array([0, 0.242, 0.970])
    top = np.array([0, 0.620, -0.200])

    def fr(v_mm, z_mm=0.0):
        return frame(top + up * v_mm * MM + np.array([0, -0.970, 0.242]) * z_mm * MM, (1, 0, 0), up)

    p = Panel(c, fr(-150), 704, 300)
    p.put(extrude([(-352, -146), (-268, -150), (268, -150), (352, -146), (352, 70), (330, 130), (-330, 130), (-352, 70)], 4, "grey", 1), 0, 0, -4)
    # Backing plate closes the space between the panel and the side walls.
    back = [(-x, y) for x, y in BACKING[::-1]]
    c.s(polygon(back + BACKING, 0, "tub"), fr(0, -14), density=0.35)
    return p, fr


def main_panel(c: Cockpit) -> None:
    p, fr = panel_base(c)
    v = lambda y: y + 150.0

    # ---- radar warning receiver and threat panel
    s = p.sub(-150, v(-78), 88, 84, mat="black")
    s.put(lathe([(43, 0), (42, 8), (40, 9), (36.5, 3)], c.seg(30, 16), "black"), 0, 0)
    rwr = p.at(-150, v(-78), 3.2 + 2.6)
    c.quad("rwr", rwr, 74, 74)
    s = p.sub(-256, v(-78), 66, 80, "THREAT WARN")
    for i, (cell, x, y) in enumerate(((56, -16, 18), (57, 16, 18), (58, -16, 0), (59, 16, 0))):
        s.lamp(x, y, cell, 26, 13)
    s.button(-16, -20, 14, 9, "SHIP@rwr_ship", size=3.0)
    s.button(0.5, -20, 14, 9, "T@rwr_separate", size=3.4)
    s.knob(20, -22, 6, 9, "@rwr_brightness", label="Threat warning DIM")
    s.text(-7, -31, "HANDOFF      DIM", 2.9)

    # ---- data entry display and fuel flow
    s = p.sub(150, v(-74), 134, 66, mat="black")
    s.put(extrude(round_rect(126, 58, 5, c.seg(3, 1)), 3, "black", 1), 0, 0)
    for sx, sy, w, h in ((0, 26.5, 122, 5), (0, -26.5, 122, 5), (-59, 0, 5, 48), (59, 0, 5, 48)):
        s.put(box(w, h, 8, "black", 1.4), sx, sy)
    c.quad("ded", p.at(150, v(-74), 3.2 + 3.6), 113, 48)
    s = p.sub(251, v(-78), 60, 72, "FUEL FLOW")
    s.digits(0, 4, 51, 40, 14)
    s.text(0, -13, "PPH", 4.2)
    s.knob(0, -26, 4.5, 8, "@fuel_flow_brightness", flutes=False, label="Fuel flow panel knob")

    # ---- displays
    for side, name in ((-1, "mfd_L"), (1, "mfd_R")):
        mfd(c, p, side * 185, v(-206), name)

    # ---- engine stack
    for y, title, unit, lo, hi, labels, node, reach, start, bands in (
        (-72, "OIL", "PSI", -150, 150, ("0", "2", "4", "6", "8", "10"), None, 17, -150, ()),
        (-132, "NOZ POS", "%", -150, 150, ("0", "20", "40", "60", "80", "100"), "needle_nozzle", 17, 0, ()),
        (-192, "RPM", "%", -150, 150, ("0", "", "20", "", "40", "", "60", "", "80", "", "100", ""), "needle_rpm", 17, 0, ((110, 136, GREEN), (136, 150, RED))),
        (-252, "FTIT", "C x100", -150, 150, ("2", "", "4", "", "6", "", "8", "", "10", "", "12"), "needle_ftit", 17, 0, ((90, 150, RED),)),
    ):
        s = p.sub(314, v(y), 62, 59, screws=False)
        s.dial(0, 0, 55, lo, hi, labels, 5 if len(labels) == 6 else 2, title, unit, bands=bands)
        if node:
            s.needle(0, 0, node, reach + 3)
        else:
            s.off_flag(0, -15)
            s.needle(0, 0, "", reach + 3, angle=start)

    # ---- miscellaneous switches: master arm, autopilot
    s = p.sub(-313, v(-172), 64, 226, "MISC")
    s.toggle(-15, 80, "RF@emission_silent", "NORM", "SILENT", 1)
    s.toggle(15, 80, "LASER@laser_arm", "ARM", "OFF", -1)
    s.toggle(-15, 40, "MASTER@master_arm", "ARM", "SIM", red=True, label="MASTER ARM", stops=(("safe", 0), ("arm", 1)))
    s.button(16, 42, 14, 14, "", "red", 6, "ALT REL@weapon_alt_release")
    s.toggle(-15, 0, "PITCH@autopilot_pitch", "ALT\nHOLD", "ATT\nHOLD", 0)
    s.toggle(15, 0, "ROLL@autopilot_roll", "HDG\nSEL", "STRG\nSEL", 0)
    s.lamp(0, -28, 61, 34, 13)
    s.button(-15, -56, 13, 13, "", "knob", 6, "ADV MODE@terrain_advanced")
    s.guarded(15, -64, "ECM ENBL@jammer_enable", "black")
    s.toggle(-15, -90, "@terrain_follow", "TF", "NORM", -1, label="ADV MODE TF")

    pedestal(c, fr)


def mfd(c: Cockpit, p: Panel, x, y, name, k=1.0, what="Lower") -> None:
    """Display with keys around it, `k` times the F-16's size. `name` None leaves
    the glass out, and `what` then says which display it is."""
    half, inner = 81.0 * k, 55.0 * k
    tag = "" if k == 1.0 else str(k)
    s = Sub(p, x, y, 162 * k, 162 * k, 0)
    s.z = 0
    s.put(extrude(round_rect(162 * k, 162 * k, 6, c.seg(3, 1)), 6, "black", 1.0), 0, 0, density=0.4)
    # Four mitred bezel sides that slope in towards the glass.
    for turn in (0.0, 90.0, 180.0, 270.0):
        w = half - 0.6
        prof = [[(-w, w, 6), (w, w, 6)], [(-w + 2, w - 2, 13), (w - 2, w - 2, 13)],
                [(-inner - 5, inner + 5, 13), (inner + 5, inner + 5, 13)], [(-inner, inner, 7.4), (inner, inner, 7.4)]]
        part = grid(prof, "black", smooth_deg=20).facing((0, 0, 900))
        s.put(part, 0, 0, 0, turn=turn, decal=True)
    edge = 68 * k
    q = [(-38 + 19 * i) * k for i in range(5)]
    # Numbered clockwise from the left end of the top row.
    places = [(a, edge) for a in q] + [(edge, -a) for a in q] + [(-a, -edge) for a in q] + [(-edge, a) for a in q]
    side = {"mfd_L": "Left", "mfd_R": "Right"}.get(name, what)
    place = side[0] if name else side.lower()
    for i, (bx, by) in enumerate(places, 1):
        s.button(bx, by, 11 * k, 9 * k, d=4.5, z=12.6, key="osb" + tag, what=f"{side} display, button {i}",
                 name=f"@osb_{place}_{i}")
        if abs(by) == edge:
            p.d.line([(x + bx, y + by * 0.90), (x + bx, y + by * 0.865)], WHITE, 0.7)
        else:
            p.d.line([(x + bx * 0.90, y + by), (x + bx * 0.865, y + by)], WHITE, 0.7)
    for sx, sy, lab, ident in ((-1, 1, "GAIN", "gain"), (1, 1, "SYM", "symbols"), (-1, -1, "BRT", "brightness"),
                           (1, -1, "CON", "contrast")):
        s.rocker(sx * 71 * k, sy * 63 * k, 9 * k, 17 * k, 6, f"{side} display, {lab}@screen_{place}_{ident}", 12.6)
        p.d.text(x + sx * 58 * k, y + sy * 75 * k, lab, 3.0)
    if name:
        c.quad(name, p.at(x, y, 7.8), 2 * inner, 2 * inner)


def pedestal_base(c: Cockpit, fr) -> Panel:
    p = Panel(c, fr(-292, 20), 198, 372)
    p.put(extrude(round_rect(198, 372, 8, c.seg(3, 1)), 190, "grey", 2.0), 0, 0, -190, density=0.6)
    return p


def pedestal(c: Cockpit, fr) -> None:
    p = pedestal_base(c, fr)
    v = lambda y: y + 292.0

    s = p.sub(-48, v(-164), 92, 88, mat="black", screws=False)
    s.dial(0, 0, 80, 0, 320, ("0", "1", "2", "3", "4", "5", "6", "7", "8"), 5, "", "", 7.0)
    s.digits(0, 11, 50, 19, 8, lift=2.2)
    s.text(-14, 11, "M", 3.6, DIM)
    s.text(0, -11, "KNOTS x100", 3.4, DIM)
    s.needle(0, 0, "needle_airspeed", 33, z=5.2)
    s = p.sub(48, v(-164), 92, 88, mat="black", screws=False)
    s.dial(0, 0, 80, 0, 360, ("0", "1", "2", "3", "4", "5", "6", "7", "8", "9", ""), 5, "", "", 7.0)
    s.digits(0, 11, 48, 30, 8, 2, lift=2.2)
    s.text(0, -11, "ALT  FT", 3.4, DIM)
    s.needle(0, 0, "needle_altimeter", 33, z=5.2)

    s = p.sub(0, v(-264), 192, 104, mat="black", screws=False)
    attitude(c, s)
    s.knob(43, -44, 5, 10, "@attitude_trim", flutes=False, label="Attitude indicator PITCH TRIM")
    marks = []
    for d in range(-5, 36):
        col = GREEN if 11 <= d <= 15 else (RED if d > 25 else WHITE)
        marks.append((d, str(d) if d % 5 == 0 else "", col))
    drum(c, s, "aoa_drum", -76, 0, 34, 24, marks, 4.5, "AOA")
    marks = [(k / 2, str(abs(k) // 2) if k % 2 == 0 else "", WHITE) for k in range(-12, 13)]
    drum(c, s, "vvi_drum", 76, 0, 34, 24, marks, 25.0, "VVI")

    s = p.sub(0, v(-390), 192, 140, mat="black", screws=False)
    hsi(c, s, 0, 10)
    s.knob(-76, 24, 9, 12, "INSTR@nav_source", ("ILS", "", "NAV", "", "TCN"))
    s.knob(76, 24, 9, 12, "FUEL QTY@fuel_gauge", ("TEST", "", "NORM", "", "EXT"))
    s.toggle(-76, -34, "@nav_beacon", "ILS", "TCN", 1, label="ILS / TCN")
    s.toggle(76, -34, "FUEL XFR@fuel_transfer", "NORM", "WING", 1)


def attitude(c: Cockpit, s: Sub) -> None:
    """The attitude ball in its ring, with the fixed aircraft symbol."""
    dial_ball(c, s, 0, 0, 46)
    ring = [(51, 0), (50, 11), (46, 12), (41, 8.0)]
    s.put(lathe(ring, c.seg(36, 18), "black"), 0, 0)
    # Aircraft symbol, bank pointer and scale on the ring.
    for sx in (-1, 1):
        s.put(box(18, 2.2, 1.0, "yellow"), sx * 20, 0, 9.6, key="adiwing")
        s.put(box(2.2, 7, 1.0, "yellow"), sx * 12, -2.6, 9.6, key="adileg")
    s.put(box(3, 3, 1.0, "yellow"), 0, 0, 9.6, key="adidot")
    for deg in (-60, -30, -20, -10, 0, 10, 20, 30, 60):
        a = math.radians(deg)
        s.put(box(1.2, 5 if deg % 30 == 0 else 3, 0.5, "white"), math.sin(a) * 42.5, math.cos(a) * 42.5, 10.2, turn=-deg, key=f"bank{deg % 30 == 0}")


def compass_card(c: Cockpit, s: Sub, x, y, r=49.0) -> None:
    """The turning card with its fixed aircraft symbol."""
    n = c.seg(36, 18)
    a = c.b.sheet.area(2 * r, 2 * r)
    a.disc(0, 0, r, FACE)
    for d in range(0, 360, 5):
        q = math.radians(d)
        r1 = r - (7 if d % 10 == 0 else 4)
        a.line([(math.sin(q) * (r - 1), math.cos(q) * (r - 1)), (math.sin(q) * r1, math.cos(q) * r1)], WHITE, 0.7)
        if d % 30 == 0:
            lab = {0: "N", 90: "E", 180: "S", 270: "W"}.get(d, str(d // 10))
            # Letters turn with the card, so draw each one rotated.
            stamp(a, math.sin(q) * (r - 13), math.cos(q) * (r - 13), lab, 8.0, d)
    a.disc(0, 0, 25, None, DIM, 0.4)
    card = polygon([(math.cos(2 * math.pi * i / n) * r, math.sin(2 * math.pi * i / n) * r) for i in range(n)], 0.0, "face")
    m = s.p.at(s.x + x, s.y + y, s.z + 3.6)
    c.b.pivots["hsi_card"] = m
    c.b.add(card, m, "hsi_card", "panel", None, 1.3, lambda p, _: a.uv(p[0], p[1]))
    # Fixed aircraft symbol and lubber line.
    s.put(box(1.6, 26, 0.6, "white"), x, y, 5.2)
    s.put(box(20, 1.8, 0.6, "white"), x, y + 2, 5.2)
    s.put(box(8, 1.6, 0.6, "white"), x, y - 10, 5.2)
    s.put(extrude([(-4, 52), (4, 52), (0, 44)], 0.8, "yellow"), x, y, 6.0)

def hsi(c: Cockpit, s: Sub, x, y) -> None:
    s.put(extrude(round_rect(112, 112, 10, c.seg(3, 1)), 3, "black", 1.0), x, y)
    n = c.seg(36, 18)
    s.put(lathe([(54, 2.5), (53, 9), (51, 9.6), (48.5, 4.0)], n, "black"), x, y)
    compass_card(c, s, x, y)
    s.knob(x - 46, y - 58, 5, 10, "@heading_set", flutes=False, label="HDG")
    s.knob(x + 46, y - 58, 5, 10, "@course_set", flutes=False, label="CRS")
    s.text(x - 32, y - 60, "HDG", 3.2)
    s.text(x + 32, y - 60, "CRS", 3.2)


def stamp(a, x, y, text, size, deg) -> None:
    """Text turned clockwise by `deg`."""
    from PIL import Image, ImageDraw
    ppm = a.s.ppm
    n = int(size * 3 * ppm)
    tile = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    ImageDraw.Draw(tile).text((n / 2, n / 2), text, font=a.s.font(int(size * 1.38 * ppm)), fill=WHITE, anchor="mm")
    tile = tile.rotate(-deg, Image.BICUBIC)
    px, py = a.at(x, y)
    a.s.img.alpha_composite(tile, (int(px - n / 2), int(py - n / 2)))


# --------------------------------------------------------------------------
# Auxiliary consoles beside the knees
# --------------------------------------------------------------------------
def aux_frame(side):
    return frame((side * 0.3115, 0.478, -0.512), (1, 0, 0), (0, 0.12, 0.07))


def left_aux(c: Cockpit) -> None:
    p = Panel(c, aux_frame(-1), 219, 142)
    p.put(box(219, 142, 40, "tub"), 0, 0, -40, density=0.4)
    s = p.sub(-34, 27, 149, 86, "LANDING GEAR / STORES")
    s.button(-58, 14, 17, 17, "", "hazard", 7, "EMER JETT@jettison_emergency")
    s.guarded(-29, 8, "GND JETT@jettison_ground", "red")
    s.toggle(-3, 10, "HOOK@hook", "UP", "DN", 1)
    s.toggle(25, 10, "CAT@stores_category", "I", "III", 1)
    s.button(56, 14, 13, 13, "", "knob", 6, "HORN SIL@gear_horn")
    s.toggle(-58, -24, "LIGHTS@lights_landing", "LDG", "TAXI")
    s.toggle(-29, -24, "BRAKES@brake_channel", "CH 1", "CH 2", 1)
    s.toggle(-3, -24, "SKID@anti_skid", "ANTI", "OFF", 1)
    s.toggle(25, -24, "PARK@parking_brake", "ON", "OFF")
    s.button(56, -24, 13, 13, "", "knob", 6, "DN REL@gear_release")
    s = p.sub(-34, -43, 149, 52, "CMDS")
    for i, (lab, cell) in enumerate((("CHAFF", 53), ("FLARE", 54))):
        s.digits(-58 + 30 * i, 1, cell, 22, 10)
        s.text(-58 + 30 * i, -11, lab, 3.2)
    s.toggle(-3, -8, "JMR@jammer_power", "ON", "OFF", -1)
    s.toggle(18, -8, "MWS@missile_warning", "ON", "OFF", -1)
    s.knob(52, -5, 9, 12, "@dispenser_mode", ("OFF", "STBY", "MAN", "SEMI", "AUTO"), label="CMDS MODE")
    gear_lever(c, p)


def gear_lever(c: Cockpit, p: Panel) -> None:
    """Lamps above, slot, and the wheel-shaped lit handle."""
    s = p.sub(75, 0, 66, 138, "WHEELS")
    for x, y, cell, lab in ((0, 47, 16, "NOSE"), (-18, 33, 17, "LEFT"), (18, 33, 18, "RIGHT")):
        s.lamp(x, y, cell, 15, 9)
    s.text(-19, 6, "UP", 4.4)
    s.text(-19, -40, "DN", 4.4)
    p.d.rect(s.x + 4, s.y - 18, 9, 66, BLACK, None, 0.5, 4)
    s.put(box(3, 70, 2, "black", 0.5), -3, -18, key="slotside")
    s.put(box(3, 70, 2, "black", 0.5), 11, -18, key="slotside")
    m = p.at(s.x + 4, s.y - 18, -30)
    c.b.pivots["gear_handle"] = m
    # Its throw is `GEAR_LEVER_DEG` in the renderer.
    throw = math.radians(21.0)
    c.controls.add("gear_handle", "Landing gear handle", "Lever", ctl.RIGHT, [("down", throw), ("up", -throw)], 0.022)
    b = c.b
    b.add(tube([(0, 0, 20), (0, 0, 72)], 3.6, c.seg(10, 6), "metal"), m, "gear_handle", "panel")
    wheel = lathe([(0, -9), (12, -9), (16, -6), (17, 0), (16, 6), (12, 9), (0, 9)] if c.high else [(0, -9), (15, -8), (17, 0), (15, 8), (0, 9)],
                  c.seg(20, 10), "white").xform(translate(0, 0, 84) @ rotate("Y", 90))
    b.add(wheel, m, "gear_handle", "panel")


def right_aux(c: Cockpit) -> None:
    p = Panel(c, aux_frame(1), 219, 142)
    p.put(box(219, 142, 40, "tub"), 0, 0, -40, density=0.4)
    s = p.sub(-58, 24, 101, 92, "CAUTION")
    for i in range(24):
        s.lamp(-36 + 24 * (i % 4), 28 - 13 * (i // 4), 24 + i, 21.5, 10.5)
    s = p.sub(25, 24, 63, 92, "FUEL QTY")
    s.dial(0, 8, 54, -150, 150, ("0", "1", "2", "3", "4", "5", "6", "7", "8"), 2, "", "LB x1000", 5.4)
    s.needle(0, 8, "needle_fuel", 19)
    s.digits(0, -30, 52, 34, 10)
    s = p.sub(83, 0, 52, 139, "HYD PRESS")
    for y, lab in ((32, "SYS A"), (-28, "SYS B")):
        s.dial(0, y, 45, -150, 150, ("0", "1", "2", "3", "4"), 2, lab, "PSI x1000", 5.0)
        s.off_flag(0, y - 14)
        s.needle(0, y, "", 16, angle=-150)
    s = p.sub(-26, -46, 165, 46, screws=False)
    for x, lab, unit in ((-60, "OXY", "LITERS"), (-20, "EPU", "FUEL %")):
        s.dial(x, 0, 38, -150, 150, ("0", "", "", "", "5") if lab == "OXY" else ("0", "", "50", "", "100"), 2, lab, unit, 4.4)
        s.off_flag(x, -12)
        s.needle(x, 0, "", 13, angle=-150)
    s.dial(20, 0, 38, 0, 360, ("12", "", "", "3", "", "", "6", "", "", "9", "", "", ""), 1, "", "ELAPSED", 4.8)
    s.needle(20, 0, "needle_clock_min", 11, z=3.4)
    s.needle(20, 0, "needle_clock_sec", 14, z=5.0, width=1.1, mat="yellow")
    s.dial(60, 0, 38, -150, 150, ("0", "10", "20", "30", "40", "50"), 2, "CABIN", "FT x1000", 4.2)
    s.off_flag(60, -12)
    s.needle(60, 0, "", 13, angle=-150)


# --------------------------------------------------------------------------
# Side consoles
# --------------------------------------------------------------------------
def left_console(c: Cockpit) -> None:
    p = Panel(c, frame((-0.3275, 0.025, -0.548), (1, 0, 0), (0, 1, 0)), 186, 772)
    p.put(box(186, 772, 60, "tub"), 0, 0, -60, density=0.4)

    s = p.sub(-52, 245, 80, 280, "THROTTLE")
    p.d.rect(s.x, s.y - 4, 15, 214, BLACK, None, 0.5, 6)
    for sx in (-1, 1):
        s.put(box(4, 220, 5, "black", 1.2), sx * 10, -4, key="thrslot")
    for y, lab in ((-96, "OFF"), (-64, "IDLE"), (46, "MIL"), (92, "MAX AB")):
        s.text(-27, y, lab, 4.0)
        p.d.line([(s.x - 16, s.y + y), (s.x - 12, s.y + y)], WHITE, 0.8)
    s.knob(28, -122, 6, 10, "@throttle_friction", label="Throttle FRICTION")
    s.text(12, -122, "FRICTION", 2.8)
    s.cutoff(26, -90, "fuel_cutoff", "Throttle CUTOFF release")
    s.text(26, -71, "IDLE", 2.7, DIM)
    s.text(26, -108.5, "CUTOFF", 2.7, DIM)

    s = p.sub(41, 339, 102, 92, "MANUAL TRIM")
    s.knob(-28, 10, 8, 14, "ROLL@trim_roll", ("L", "", "", "", "R"), label="ROLL TRIM", centre=True)
    s.knob(28, 10, 8, 14, "YAW@trim_yaw", ("L", "", "", "", "R"), label="YAW TRIM", centre=True)
    s.toggle(-28, -30, "TRIM/AP@trim_disconnect", "DISC", "NORM", -1)
    wheel = lathe([(0, -5), (13, -5), (14, 0), (13, 5), (0, 5)], c.seg(18, 9), "knob", 40, 0.06 if c.high else 0).xform(rotate("Y", 90))
    trim = c.controls.add("trim_pitch", "PITCH TRIM wheel", "Knob", ctl.RIGHT, [("nose down", 0.0), ("nose up", 2.6)], 0.015)
    s.moving(trim, 28, -28, 1.0, (wheel, np.eye(4), "trimwheel", 1.0, 0))
    s.text(28, -10, "PITCH", 3.3)

    s = p.sub(41, 244, 102, 94, "FLT CONTROL")
    s.guarded(-34, 8, "DIGITAL@fcs_mode", "red")
    s.toggle(0, 10, "ALT FLAPS@flaps", "EXT", "NORM", -1)
    s.toggle(32, 10, "FLYUP@fly_up", "ENBL", "DSBL", 1)
    s.toggle(-34, -30, "FLCS@fcs_reset", "RESET", "OFF", 0, spring=True)
    s.toggle(0, -30, "LE FLAPS@flaps_leading_edge", "AUTO", "LOCK", 1)
    s.button(32, -30, 13, 13, "BIT@fcs_test", "knob", 6)

    s = p.sub(41, 150, 102, 90, "TEST")
    s.button(-34, 12, 13, 13, "", "knob", 6, "FIRE & OHT@fire_test")
    s.button(0, 12, 13, 13, "", "knob", 6, "MAL & IND@lamp_test")
    s.toggle(33, 10, "PROBE@probe_heat", "HEAT", "TEST", 0)
    s.toggle(-34, -28, "EPU/GEN@emergency_power_test", "TEST", "OFF", -1)
    s.toggle(0, -28, "FLCS PWR@fcs_power_test", "TEST", "NORM", -1)
    s.toggle(33, -28, "OXY QTY@oxygen_test", "TEST", "NORM", -1)

    s = p.sub(0, 59, 184, 88, "EXT LIGHTING")
    s.knob(-68, -4, 9, 13, "ANTI-COLL@lights_strobe", ("OFF", "1", "2", "3", "4"))
    s.toggle(-34, 6, "FLASH@lights_flash", "STDY", "", 1, stops=(("steady", 1), ("flash", -1)))
    s.toggle(-34, -26, "@lights_exterior", "WING", "OFF", label="WING / TAIL position lights")
    s.knob(0, -4, 9, 13, "FORM@lights_formation")
    s.knob(36, -4, 9, 13, "MASTER@lights_master", ("OFF", "", "", "", "NORM"))
    s.knob(70, -4, 9, 13, "AR LT@lights_refuel")

    s = p.sub(-47, -22, 90, 70, "EPU")
    s.guarded(-22, -6, "ON@emergency_power_on", "black")
    s.guarded(8, -6, "OFF@emergency_power_off", "black")
    s.text(32, 12, "RUN", 3.6)
    s.button(32, -3, 14, 9, "", "face", 3, moves=False)
    s.button(32, -18, 14, 9, "", "face", 3, moves=False)
    s = p.sub(47, -22, 90, 70, "ELEC")
    s.toggle(-33, -6, "MAIN PWR@battery", "MAIN", "OFF")
    s.toggle(-10, -6, "GEN@generator", "ON", "OFF", label="Main generator")
    s.button(14, -5, 12, 12, "", "knob", 6, "CAUT RST@electric_reset")
    for i in range(2):
        s.button(34, 6 - 16 * i, 14, 9, "", "face", 3, moves=False)

    s = p.sub(0, -98, 184, 78, "ENG & JET START")
    s.toggle(-66, -4, "JFS@starter", "START 2", "START 1", label="JFS START 2", stops=(("off", 0), ("start", 1)))
    s.guarded(-24, -8, "ENG CONT@engine_control", "black")
    s.toggle(14, -4, "AB RESET@afterburner_reset", "RESET", "NORM", -1)
    s.toggle(54, -4, "MAX PWR@engine_max_power", "ON", "OFF", -1)

    s = p.sub(0, -180, 184, 82, "AUDIO 1")
    for i, lab in enumerate(("COMM 1@radio_1_volume", "COMM 2@radio_2_volume", "SEC V@secure_volume", "MSL@missile_volume",
                             "TF@terrain_volume", "THREAT@rwr_volume")):
        s.knob(-72 + 29 * i, 2, 7, 12, lab)
        s.text(-72 + 29 * i, -22, ("SQL", "SQL", "", "TONE", "", "TONE")[i], 3.0, DIM)
    s = p.sub(0, -260, 184, 74, "AUDIO 2")
    for i, lab in enumerate(("INTERCOM@intercom_volume", "TACAN@tacan_volume", "ILS@ils_volume")):
        s.knob(-66 + 38 * i, 0, 8, 12, lab)
    s.toggle(50, 0, "HOT MIC@intercom_hot_mic", "ON", "OFF", -1)
    s.toggle(76, 0, "@iff_antenna", "UPPER", "LOWER", 1, label="IFF ANT SEL")
    s = p.sub(0, -342, 184, 86, "ANTI-G")
    s.put(lathe([(20, 0), (20, 6), (13, 8), (12, 22), (0, 22)], c.seg(16, 8), "steel"), -40, -4)
    s.button(20, 0, 22, 22, "TEST@suit_test", "knob", 7, what="ANTI-G TEST")
    # G-suit hose runs back to the seat.
    c.s(tube(hose_points([(-0.367, -0.321, -0.525), (-0.36, -0.33, -0.44), (-0.27, -0.28, -0.42), (-0.205, -0.20, -0.52)], c.seg(8, 4)),
             11, c.seg(10, 6), "rubber"), density=0.7)
    s = wall_box(c, -1, 0.262, 84, "CANOPY / DISPENSE")
    s.toggle(-20, -5, "@canopy_switch", "OPEN", "CLOSE", label="CANOPY")
    s.button(22, -5, 20, 13, "CHAFF\nFLARE@flare", "yellow", 6, size=3.2)


def wall_box(c: Cockpit, side, f, w, title, h=42) -> Sub:
    """Small panel on the side wall under the canopy rail, `f` metres ahead of
    the eye, tipped up towards it."""
    p = Panel(c, frame((side * 0.424, f, -0.400), (0, -side, 0), (side * 0.40, 0, 1)), w, h)
    p.put(box(w, h, 26, "black", 2.0), 0, 0, -26, density=0.5)
    return p.sub(0, 0, w, h, title, screws=False)


def right_console(c: Cockpit) -> None:
    p = Panel(c, frame((0.3275, 0.025, -0.548), (1, 0, 0), (0, 1, 0)), 186, 772)
    p.put(box(186, 772, 60, "tub"), 0, 0, -60, density=0.4)

    s = p.sub(-42, 339, 100, 92, "SNSR PWR")
    for i, lab in enumerate(("L HDPT@sensor_station_left", "R HDPT@sensor_station_right")):
        s.toggle(-26 + 50 * i, 12, lab, "ON", "OFF", -1)
    for i, lab in enumerate(("FCR@radar_power", "RDR ALT@radar_altimeter")):
        s.toggle(-26 + 50 * i, -28, lab, "ON", "OFF", 1)
    s = p.sub(-42, 243, 100, 96, "HUD")
    for i, lab in enumerate(("VV/VAH@hud_velocity", "ATT/FPM@hud_attitude", "DED DTA@hud_data", "DEPR RT@hud_reticle_mode", "CAS@hud_airspeed",
                             "ALT@hud_altitude", "DAY@hud_day", "TEST@hud_test")):
        s.toggle(-39 + 24.5 * (i % 4), 14 - 40 * (i // 4), lab, pos=(1, 0, 1, -1)[i % 4])
    s = p.sub(-42, 138, 100, 110, "INTERIOR LIGHTS")
    for i, lab in enumerate(("CONSOLE@lights_panel", "INSTR@lights_instruments", "DATA@lights_data", "FLOOD CON@lights_flood",
                             "FLOOD INS@lights_flood_instruments", "MAL IND@lights_warning")):
        s.knob(-32 + 32 * (i % 3), 18 - 47 * (i // 3), 8, 12, lab)
    s = p.sub(-42, 46, 100, 70, "ZEROIZE / VOICE")
    s.guarded(-30, -8, "ZERO@zeroize", "red")
    s.toggle(4, -6, "VMS@voice_warning", "ON", "INHIB", 1)
    s.toggle(32, -6, "PLAIN@secure_mode", "CRAD", "NORM", -1)
    s = p.sub(-42, -29, 100, 76, "AIR COND")
    s.knob(-26, -5, 9, 13, "TEMP@air_temperature", ("COLD", "", "AUTO", "", "HOT"))
    s.knob(24, -5, 9, 13, "SOURCE@air_source", ("OFF", "NORM", "", "DUMP", "RAM"))

    # Stick base and padded armrest.
    s = p.sub(50, 296, 82, 180, "", mat="black")
    s.text(0, -78, "ARMREST  ADJ", 3.0, DIM)
    arm = [superellipse(33, h, c.seg(18, 10), 3.0) for h in (10, 21, 24, 24, 21, 9)]
    ys = (192, 180, 140, 40, -4, -16)
    rings = [[(50 + x, y, 24 + z) for x, z in ring] for ring, y in zip(arm, ys)]
    p.put(loft(rings, "fabric"), density=0.7, atlas="tub")
    p.put(box(50, 180, 16, "black", 2), 50, 88, 0)

    s = p.sub(0, -109, 184, 82, "AVIONICS POWER")
    for i, lab in enumerate(("MMC@power_mission_computer", "ST STA@power_stores", "MFD@power_displays", "UFC@power_up_front",
                             "GPS@power_gps", "DL@power_datalink")):
        s.toggle(-76 + 21 * i, -4, lab, pos=1)
    s.knob(62, -6, 10, 13, "INS@ins_mode", ("OFF", "ALGN", "NAV", "CAL", "ATT"))

    s = p.sub(0, -208, 184, 114, "OXYGEN")
    s.dial(-58, 10, 50, -150, 150, ("0", "1", "2", "3", "4", "5"), 2, "PSI", "x100", 5.0)
    s.off_flag(-58, -4)
    s.needle(-58, 10, "", 18, angle=-150)
    for i, (mat, lab, a, d) in enumerate((("red", "EMER", "EMER", "NORM"), ("white", "DILUTER", "100%", "NORM"), ("metal", "SUPPLY", "ON", "OFF"))):
        x = -8 + 36 * i
        s.text(x, 34, lab, 3.4)
        s.text(x, 26, a, 2.8, DIM)
        s.text(x, -24, d, 2.8, DIM)
        s.lever(x, 1, mat, f"OXYGEN {lab}@oxygen_{('emergency', 'diluter', 'supply')[i]}", a, d)
    s.lamp(-58, -36, 8, 26, 12)
    s.text(28, -40, "REGULATOR  CRU-73 TYPE", 3.0, DIM)

    s = p.sub(0, -327, 184, 116, "DATA TRANSFER")
    s.put(box(96, 58, 12, "black", 2.0), -34, -4)
    s.put(box(80, 7, 3, "face", 0.6), -34, 8, 12)
    s.put(tube([(-66, -18, 12), (-66, -18, 24), (-2, -18, 24), (-2, -18, 12)], 3, c.seg(8, 5), "steel"), 0, 0)
    s.toggle(44, 0, "ANT SEL@radio_antenna", "UPPER", "LOWER", 0)
    s.toggle(72, 0, "ANTI-ICE@anti_ice_engine", "ON", "OFF", 0)

    # Oxygen and communications hose with clip.
    pts = hose_points([(0.30, -0.36, -0.53), (0.27, -0.30, -0.40), (0.215, -0.20, -0.40), (0.14, -0.16, -0.46), (0.07, -0.13, -0.42)], c.seg(14, 5))
    rad = [14.0 + (1.6 if i % 2 else 0.0) for i in range(len(pts))] if c.high else 14.0
    c.s(tube(pts, rad, c.seg(12, 6), "rubber"), density=0.7)
    c.s(lathe([(18, 0), (19, 10), (17, 34), (10, 38), (0, 38)], c.seg(14, 7), "steel"),
        translate(0.07, -0.135, -0.435) @ rotate("X", 30), density=0.7)


def hose_points(ctrl_m, n):
    return smooth_path([(1e3 * a, 1e3 * b, 1e3 * c_) for a, b, c_ in ctrl_m], n)


# --------------------------------------------------------------------------
# Stick, throttle, pedals
# --------------------------------------------------------------------------
def node_frame(c: Cockpit, name, origin) -> np.ndarray:
    m = TO_BLENDER @ translate(*origin)
    c.b.pivots[name] = m
    return m


def grip(sections, n, mat, power=2.6):
    """Lofted hand grip from (x, y, z, half width, half depth, lean deg)."""
    rings = []
    for x, y, z, rx, ry, lean in sections:
        t = math.tan(math.radians(lean))
        rings.append([(x + a, y + b, z + b * t) for a, b in superellipse(rx, ry, n, power)])
    return loft(rings, mat)


def stick(c: Cockpit, origin=(0.3775, 0.318, -0.545), lift=0.0) -> None:
    """x right, y forward, z up. The side stick pivots at the console top; with
    `lift` metres the grip stands that far above its pivot, on a shaft."""
    base = node_frame(c, "stick", origin)
    m = base @ translate(0, 0, lift) if lift else base

    def add(part, mm=None, density=1.0):
        c.b.add(part, m if mm is None else m @ mm, "stick", "tub", None, density)

    n = c.seg(20, 10)
    boot = [(34, 0), (33, 5), (27, 9), (28, 14), (22, 18), (23, 23), (17, 28), (0, 28)] if c.high else [(34, 0), (27, 12), (17, 28), (0, 28)]
    c.b.add(lathe(boot, n, "rubber"), base, "stick", "tub", None, 1.0)
    if lift:
        c.b.add(tube([(0, 0, 10), (0, 0, 1e3 * lift * 0.6), (0, 0, 1e3 * lift + 30)], 12, n, "steel"), base, "stick", "tub", None, 0.7)
    secs = [(0, 0, 24, 15, 17, 0), (0, 0, 32, 19, 22, 0), (0, 1, 40, 17, 21, 4), (0, 3, 56, 16, 20, 8), (0, 4, 72, 17, 21, 8), (0, 5, 88, 16, 20, 10),
            (0, 8, 102, 16.5, 21, 12), (-1, 11, 114, 20, 25, 14), (-2, 13, 128, 23, 29, 18), (-2, 13, 142, 22, 28, 22), (-2, 12, 150, 17, 21, 24)]
    if not c.high:
        secs = [secs[i] for i in (0, 1, 3, 6, 8, 9, 10)]
    add(grip(secs, n, "black"))
    # Hand rest flange at the base and the paddle in front of it.
    add(grip([(8, -2, 36, 22, 22, 0), (9, -3, 40, 25, 25, 0), (8, -2, 44, 21, 21, 0)], n, "black"))
    add(box(15, 4, 34, "steel", 1.2), translate(0, 0.031, 0.036) @ rotate("X", -10))
    # Trigger with guard.
    trig = [(0, 0), (9, 4), (12, 14), (8, 26), (0, 30)]
    add(extrude(trig, 11, "steel", 1.5).xform(translate(-7, 0, 0) @ rotate("Y", 90) @ rotate("Z", 90)).outward(), translate(0, 0.030, 0.086))
    # Top face: trim hat, weapon release, and the management hats.
    top = translate(-0.002, 0.012, 0.150) @ rotate("X", 24)
    hat = lathe([(5.4, 0), (4.4, 5), (5.6, 7), (4.6, 9.4), (0, 10)] if c.high else [(5.4, 0), (5.4, 7), (0, 10)], c.seg(12, 6), "knob")

    def hat_at(mm):
        c.b.add(hat, m @ mm, "stick", "tub", "hat", 0.9)

    hat_at(top @ translate(0.004, -0.004, -0.002))
    add(lathe([(6.4, 0), (6.0, 4), (4.4, 5), (0, 5.4)], c.seg(14, 7), "red"), top @ translate(-0.011, 0.004, -0.004))
    face = translate(-0.004, -0.016, 0.128) @ rotate("X", 108)
    hat_at(face @ translate(-0.008, 0.006, -0.002))
    hat_at(face @ translate(0.010, -0.002, -0.002))
    hat_at(translate(-0.022, 0.006, 0.122) @ rotate("Y", -90))
    add(lathe([(5, 0), (4.6, 3.5), (0, 4)], c.seg(12, 6), "knob"), translate(-0.0165, 0.006, 0.098) @ rotate("Y", -90))


def throttle(c: Cockpit) -> None:
    """Single-engine throttle; pivots 0.2 m below the console so it slides."""
    m = node_frame(c, "throttle", (-0.3795, 0.266, -0.745))

    def add(part, mm=None, key=None):
        c.b.add(part, m if mm is None else m @ mm, "throttle", "tub", key)

    n = c.seg(20, 10)
    add(box(9, 26, 62, "steel", 1.0), translate(0, 0, 0.182))
    # Barrel grip: long axis across the cockpit, leaning in to the hand.
    grip_m = translate(0.004, 0.0, 0.262) @ rotate("Y", 76)
    secs = [(0, 0, -34, 17, 20, 0), (0, 0, -31, 21, 25, 0), (1, 0, -18, 23, 28, 0), (1, 1, 0, 23, 29, 0), (0, 2, 20, 22, 28, 0), (0, 3, 40, 21, 26, 0), (0, 3, 50, 19, 23, 0), (0, 3, 54, 14, 17, 0)]
    if not c.high:
        secs = [secs[i] for i in (0, 1, 3, 5, 6, 7)]
    add(grip(secs, n, "black", 2.9), grip_m)
    # Thumb side (inboard end): cursor, comms and dogfight switches.
    end = grip_m @ translate(0, 0.003, 0.054)
    hat = lathe([(6, 0), (5, 4), (6, 6), (0, 8)], c.seg(12, 6), "knob")
    add(hat, end @ translate(-0.005, 0.008, -0.001), "thrhat")
    add(hat, end @ translate(0.006, -0.008, -0.001), "thrhat")
    add(box(8, 14, 6, "steel", 1.2), end @ translate(-0.007, -0.010, -0.003))
    # Finger side (front): antenna and range wheels.
    for z in (-0.016, 0.004, 0.026):
        add(lathe([(0, -4), (8, -4), (9, 0), (8, 4), (0, 4)], c.seg(12, 7), "knob", 40, 0.06 if c.high else 0),
            grip_m @ translate(0, 0.026, z) @ rotate("Y", 0), "thrwheel")
    add(box(12, 8, 5, "steel", 1.0), grip_m @ translate(-0.022, 0.002, 0.018) @ rotate("Y", -90))


def pedals(c: Cockpit, plate="steel") -> None:
    m = node_frame(c, "pedals", (0.0, 0.83, -0.80))
    for side in (-1, 1):
        base = m @ translate(side * 0.135, 0, 0) @ rotate("X", 62)
        c.b.add(extrude(round_rect(96, 128, 10, c.seg(3, 1)), 10, plate, 2.0), base, "pedals", "tub", "pedal")
        for k in range(c.seg(6, 0)):
            c.b.add(box(78, 7, 4, "rubber", 1.0), base @ translate(0, -0.045 + 0.018 * k, 0.010), "pedals", "tub", "tread", 0.5)
        c.b.add(box(100, 14, 26, "steel", 2.0), base @ translate(0, -0.070, 0), "pedals", "tub", "toe", 0.6)
        c.b.add(tube([(0, 0, 0), (0, 90, 60)], 9, c.seg(8, 5), "steel"), m @ translate(side * 0.135, 0, 0), "pedals", "tub", "pedarm", 0.5)


# --------------------------------------------------------------------------
# Tub, walls, seat, canopy
# --------------------------------------------------------------------------
def tub(c: Cockpit) -> None:
    n = c.seg(14, 6)
    fs = np.linspace(0.66, -0.62, n + 1)
    for side in (-1, 1):
        pts = [[(1e3 * side * (r if f < 0.4 else r - 0.25 * (f - 0.4) ** 2), 1e3 * f, 1e3 * u) for r, u in wall_profile(f)] for f in fs]
        c.s(grid(pts, "wall").facing((0, 0, -300)), density=0.7)
        # Frames and a stiffener along the wall.
        for f in (0.36, 0.17, -0.02, -0.21, -0.40):
            path = [(1e3 * side * (r - 0.004), 1e3 * f, 1e3 * u) for r, u in wall_profile(f)]
            c.s(tube(path, 5.5, c.seg(6, 4), "wall"), density=0.5)
        # Padded kick panels between the frames.
        for f in (0.265, 0.075, -0.115, -0.305):
            m = frame((side * 0.4445, f, -0.420), (0, -side, 0), (0, 0, 1))
            c.s(extrude(round_rect(150, 92, 12, c.seg(3, 1)), 7, "tub", 3.0), m, density=0.7)
        # Wire bundles with clamps.
        for k, (r, u) in enumerate(((0.430, -0.330), (0.434, -0.345), (0.438, -0.362))[: c.seg(3, 1)]):
            wob = [(1e3 * side * (r + 0.002 * math.sin(9 * f + k)), 1e3 * f, 1e3 * (u + sill_shift(f)[1] + 0.003 * math.sin(14 * f + 2 * k))) for f in np.linspace(0.6, -0.55, c.seg(20, 8))]
            c.s(tube(wob, 4.0, c.seg(6, 4), ("black", "strap", "rubber")[k]), density=0.4)
        # Inner faces of the consoles, down to the floor.
        c.s(grid([[(side * 235, f, -548), (side * 215, f, -905)] for f in np.linspace(560, -400, 5)], "tub").facing((0, 0, -700)), density=0.5)
        c.s(grid([[(side * 340, f, -905), (0, f, -905)] for f in np.linspace(1000, -400, 5)], "tub").facing((0, 0, 0)), density=0.35)
        # Leg tunnel ahead of the panel.
        c.s(grid([[(side * 330, f, -400), (side * 330, f, -905)] for f in (560, 1000)], "tub").facing((0, 700, -700)), density=0.3)
        c.s(grid([[(side * 215, 560, -560), (side * 330, 560, -560)], [(side * 215, 560, -905), (side * 330, 560, -905)]], "tub").facing((0, 0, -700)), density=0.3)
    c.s(grid([[(-330, 1000, -400), (330, 1000, -400)], [(-330, 1000, -905), (330, 1000, -905)]], "tub").facing((0, 0, -700)), density=0.3)
    c.s(grid([[(-330, 640, -470), (330, 640, -470)], [(-330, 1000, -400), (330, 1000, -400)]], "tub").facing((0, 800, -900)), density=0.3)
    # Rear bulkhead, side fillers and shelf.
    c.s(grid([[(-440, -620, -905), (440, -620, -905)], [(-440, -620, -250), (440, -620, -250)]], "wall").facing((0, 0, -400)), density=0.4)
    for side in (-1, 1):
        c.s(grid([[(side * 235, -360, -548), (side * 430, -360, -548)], [(side * 235, -620, -548), (side * 430, -620, -548)]], "tub").facing((0, 0, 0)), density=0.4)
    wall_details(c)
    # Canopy jettison handle (left) and utility light (right).
    low = [translate(0, 0, sill_shift(f)[1]) for f in (0.06, 0.16, 0.25)]
    c.s(tube([(-424, 90, -318), (-398, 90, -322), (-398, 30, -322), (-424, 30, -318)], 5.5, c.seg(8, 5), "hazard"), low[0])
    c.s(tube([(418, 150, -300), (396, 150, -300), (384, 175, -306)], 5, c.seg(8, 5), "black"), low[1])
    c.s(lathe([(10, 0), (13, 26), (11, 27), (0, 24)], c.seg(14, 7), "black"), low[1] @ translate(0.386, 0.168, -0.304) @ rotate("X", -100))
    # Spare canopy lock crank under the left rail.
    c.s(lathe([(15, 0), (15, 6), (6, 8), (0, 8)], c.seg(14, 7), "steel"), low[2] @ frame((-0.424, 0.245, -0.322), (0, 1, 0), (0, 0, 1)))
    c.s(box(12, 58, 7, "steel", 1.5), low[2] @ frame((-0.414, 0.262, -0.330), (0, 1, 0), (0, 0.45, 1)))


def wall_details(c: Cockpit) -> None:
    """Placards, map pouch, air vents, connectors and rivets on the side walls."""
    for side in (-1, 1):
        def on_wall(f, u, lift=0.0):
            return frame((side * (0.4445 - lift), f, u), (0, -side, 0), (0, 0, 1))

        texts = (("CANOPY JETTISON\nPULL", 0.06, 62), ("WARNING\nSEAT PIN", -0.16, 56)) if side < 0 else \
                (("OXYGEN\nCHECK HOSE", 0.02, 58), ("DEFOG  VENT", 0.33, 54))
        for text, f, w in texts:
            p = Panel(c, frame((side * 0.4405, f, -0.386 + sill_shift(f)[1]), (0, -side, 0), (side * 0.10, 0, 1)), w, 22)
            p.d.rect(0, 0, w, 22, (150, 30, 24, 255) if side < 0 else (30, 32, 34, 255), WHITE, 0.6)
            p.d.text(0, 0, text, 5.0)
            p.put(box(w, 22, 1.2, "face"), decal=True)
        if side < 0:
            # Canvas pouch for maps and checklists.
            c.s(extrude(round_rect(170, 104, 12, c.seg(3, 1)), 22, "fabric", 6), on_wall(-0.20, -0.470, 0.004))
            c.s(extrude(round_rect(174, 40, 8, c.seg(3, 1)), 5, "fabric", 2), on_wall(-0.20, -0.434, 0.026))
            for df in (-0.05, 0.05):
                c.s(box(14, 60, 3, "strap", 0.8), on_wall(-0.20 + df, -0.444, 0.031), key="pouchstrap")
        else:
            c.s(extrude(round_rect(92, 40, 6, c.seg(3, 1)), 14, "black", 2.5), on_wall(0.20, -0.455, 0.0))
        # Eyeball air vent near the front of each wall.
        ring = [(26, 0), (25, 7), (20, 9), (17, 5), (9, 10), (0, 11)]
        c.s(lathe(ring, c.seg(20, 9), "black"), on_wall(0.445, -0.405 + sill_shift(0.445)[1], 0.010), key="vent")
        # Round connectors with their plugs, and rivets along the stiffeners.
        for k, f in enumerate((0.30, 0.10, -0.08, -0.27)):
            c.s(lathe([(9, 0), (9, 5), (7, 6), (7, 16), (4.5, 18), (0, 18)], c.seg(12, 6), "steel"), on_wall(f + 0.02 * (k % 2), -0.497, 0.0), key="plug", density=0.6)
        if c.high:
            for f in np.arange(-0.44, 0.40, 0.024):
                c.s(lathe([(2.2, 0), (1.6, 0.9), (0, 1.1)], 6, "steel"), on_wall(f, -0.3745 + min(0.0, sill_shift(f)[1]), 0.0005), key="rivet", density=0.5)
            for f in (0.36, 0.17, -0.02, -0.21, -0.40):
                for u in np.arange(-0.54, -0.36 + min(0.0, sill_shift(f)[1]), 0.022):
                    r_wall = float(np.interp(u, (-0.56, -0.47, -0.37), (0.425, 0.446, 0.446)))
                    m = frame((side * (r_wall - 0.0035), f + 0.0115, u), (0, -side, 0), (0, 0, 1))
                    c.s(lathe([(2.2, 0), (1.6, 0.9), (0, 1.1)], 6, "steel"), m, key="rivet", density=0.5)


def seat(c: Cockpit) -> None:
    """ACES II style seat: only surfaces the pilot can turn and see."""
    n = c.seg(16, 8)
    # Cushions are flattened lofts from front to back.
    pan = []
    for f, u, h, w in ((330, -772, 10, 180), (318, -758, 26, 192), (250, -762, 34, 196), (100, -790, 34, 196), (-40, -806, 30, 192), (-80, -806, 12, 180)):
        pan.append([(x, f, u + z) for x, z in superellipse(w, h, n, 3.4)])
    c.s(loft(pan, "fabric"), density=0.55)
    c.s(box(420, 440, 70, "tub", 6), translate(0, 0.11, -0.900), density=0.4)
    back = []
    for t, h, w in ((0.0, 10, 170), (0.04, 26, 184), (0.35, 34, 186), (0.75, 30, 180), (0.96, 22, 160), (1.0, 8, 140)):
        f, u = -70 - 235 * t, -790 + 560 * t
        nrm = np.array([0, 0.92, 0.39])
        back.append([(x, f + nrm[1] * z, u + nrm[2] * z) for x, z in superellipse(w, h, n, 3.4)])
    c.s(loft(back, "fabric"), density=0.5)
    for side in (-1, 1):
        rail = [(350, -880), (350, -720), (300, -668), (60, -690), (-60, -690), (-290, -140), (-390, -140), (-390, -880)]
        part = extrude([(a, b) for a, b in rail], 14, "steel", 2.5)
        m = frame((side * 0.212, 0, 0), (0, side, 0), (0, 0, 1))
        if side < 0:
            part = extrude([(-a, b) for a, b in rail], 14, "steel", 2.5)
        c.s(part.xform(translate(0, 0, -14)), m, density=0.4)
        inner = extrude([(-a if side > 0 else a, b) for a, b in rail], 1, "steel")
        c.s(inner, frame((side * 0.198, 0, 0), (0, -side, 0), (0, 0, 1)), density=0.35)
        # Lap belt with buckle, lying across the cushion.
        belt = [(196, 20, -700), (170, 40, -716), (120, 80, -722), (60, 120, -724)]
        ribbon = [[(side * x + 0, y + dy, z) for x, y, z in belt] for dy in (0, 44)]
        c.s(grid(smooth_rows(ribbon, c.seg(4, 1)), "strap").facing((0, 0, 0)), density=1.0)
        turn = frame((side * 0.052, 0.147, -0.7225), (0.9, 0.43 * side, 0), (-0.43 * side, 0.9, 0))
        c.s(extrude(round_rect(34, 46, 5, c.seg(3, 1)), 4, "steel", 1.2), turn)
        c.s(extrude(round_rect(20, 26, 3, c.seg(2, 1)), 3, "metal", 1.0), turn @ translate(0, 0, 0.004), key="buckle")
        # Shoulder harness from the headrest down the back.
        har = [(70, -262, -150), (78, -232, -250), (92, -170, -380), (110, -110, -520), (130, -62, -650)]
        ribbon = [[(side * (x + dx), y + 30, z + 12) for x, y, z in har] for dx in (0, 44)]
        c.s(grid(smooth_rows(ribbon, c.seg(4, 1)), "strap").facing((0, 0, 0)), density=0.9)
    # Ejection handle between the knees.
    loop = hose_points([(-0.036, 0.352, -0.735), (-0.044, 0.352, -0.672), (-0.030, 0.350, -0.640), (0.030, 0.350, -0.640), (0.044, 0.352, -0.672), (0.036, 0.352, -0.735)], c.seg(5, 2))
    c.s(tube(loop, 8.0, c.seg(10, 6), "hazard"))
    c.s(box(110, 30, 26, "black", 3), translate(0, 0.352, -0.755))
    # Safety lever on the left rail.
    c.s(box(9, 58, 9, "hazard", 2), frame((-0.222, 0.240, -0.668), (0, 0.98, 0.2), (-1, 0, 0)))
    # Headrest, parachute box and pitot arms.
    c.s(box(300, 200, 330, "tub", 8), translate(0, -0.400, -0.250), density=0.4)
    headrest_details(c)
    pad = [[(x, -296 + d, -30 + z) for x, z in superellipse(w, h, n, 3.6)] for d, w, h in ((0, 96, 74), (30, 104, 82), (46, 92, 70))]
    c.s(loft(pad, "fabric"), density=0.8)
    for side in (-1, 1):
        c.s(tube([(side * 160, -330, -20), (side * 178, -330, 96), (side * 178, -300, 130)], 7, c.seg(8, 5), "steel"), density=0.6)
        c.s(box(26, 90, 150, "black", 3), translate(side * 0.172, -0.37, -0.12), density=0.5)


def headrest_details(c: Cockpit) -> None:
    """Seams, webbing, handles, placards and fasteners around the headrest."""
    face = lambda x, u, d=0.0: frame((x * MM, -0.300 + d * MM, u * MM), (-1, 0, 0), (0, 0, 1))
    n = c.seg(8, 4)
    # Piping round the pad and two sewn seams across it.
    for d, w, h in ((33, 105, 83), (47, 88, 66)):
        ring = [(x, -296 + d, -30 + z) for x, z in superellipse(w, h, c.seg(24, 12), 3.6)]
        c.s(tube(ring + ring[:1], 2.4, c.seg(6, 4), "strap"), density=0.6)
    for u in (-58, -2):
        c.s(tube([(-84, -248.5, u), (84, -248.5, u)], 1.8, c.seg(6, 4), "strap"), key="padseam", density=0.6)
    # Webbing loop over the pad and inertia-reel strap guides below it.
    for side in (-1, 1):
        c.s(box(34, 3, 128, "strap", 0.8), translate(side * 0.124, -0.2985, -0.045), key="headweb", density=0.8)
        c.s(extrude(round_rect(62, 20, 5, c.seg(3, 1)), 12, "steel", 2), face(side * 78, -146), key="reel")
        c.s(extrude(round_rect(48, 7, 3, c.seg(2, 1)), 1, "black"), face(side * 78, -146, 12.2), key="reelslot")
        c.s(tube([(side * 112, -298, -178), (side * 112, -280, -186), (side * 112, -280, -236), (side * 112, -298, -244)], 4, n, "steel"), key="seatgrab")
        for u in (-104, -196, -290, -376):
            c.s(lathe([(5, 0), (4.4, 2.2), (2.4, 2.4), (2.2, 1.4), (0, 1.4)], n, "steel"), face(side * 138, u), key="seatbolt")
    for x, text, col in ((-1, "DANGER\nEJECTION SEAT", (150, 30, 24, 255)), (1, "PARACHUTE\nINSPECT  DATE", (30, 32, 34, 255))):
        p = Panel(c, face(x * 40, -200), 66, 26)
        p.d.rect(0, 0, 66, 26, col, WHITE, 0.6)
        p.d.text(0, 0, text, 5.4)
        p.put(box(66, 26, 1.2, "face"), decal=True)


def smooth_rows(rows, n):
    return [smooth_path(r, n) for r in rows]


def rail(c: Cockpit, add, fs, side) -> None:
    """The sill of the canopy along forward positions `fs`, with its seal."""
    prof = [(-0.012, -0.018), (-0.014, 0.014), (-0.004, 0.024), (0.012, 0.026), (0.022, 0.006), (0.016, -0.020)]
    rows = [[(1e3 * side * max(rail_r(f) + a, 0.0), 1e3 * f, 1e3 * (rail_u(f) + b)) for a, b in prof] for f in fs]
    add(grid(rows, "black", smooth_deg=35).facing((0, 100, 300)))
    # Rubber seal line on top of the rail.
    seal = [(1e3 * side * max(rail_r(f) + 0.004, 0.0), 1e3 * f, 1e3 * (rail_u(f) + 0.0265)) for f in fs]
    add(tube(seal, 3.2, c.seg(6, 4), "rubber"), 0.4)


def canopy(c: Cockpit, front=1.318) -> None:
    """Frame and handle move with the canopy node; the pivot is its rear hinge.
    The moving sill begins `front` metres ahead of the eye."""
    m = node_frame(c, "canopy", (0.0, -0.62, -0.262))
    inv = np.linalg.inv(m) @ TO_BLENDER

    def add(part, density=0.7, mm=None):
        c.b.add(part, TO_BLENDER if mm is None else TO_BLENDER @ mm, "canopy", "tub", None, density)

    k = c.seg(30, 14)
    fs = front - (front + 0.62) * (np.linspace(0, 1, k + 1) ** 1.55)
    for side in (-1, 1):
        rail(c, add, fs, side)
        for f in np.linspace(0.42, -0.52, c.seg(9, 0)):
            c.b.add(lathe([(4, 0), (3.6, 1.6), (0, 2)], 8, "steel"),
                    TO_BLENDER @ frame((side * (rail_r(f) - 0.0135), f, rail_u(f) - 0.004), (0, side, 0), (0, 0, 1)), "canopy", "tub", "railscrew", 0.6)
        # Mirrors are not fitted on the F-16; the grab handle is.
        add(tube([(side * 398, 330, -262), (side * 380, 322, -258), (side * 380, 232, -258), (side * 398, 224, -262)], 5, c.seg(8, 5), "steel"))
    # Rear bow with the fixed section behind it.
    for f, w in ((-0.60, 30), (-0.70, 14)):
        arch = []
        for t in np.linspace(0, math.pi, c.seg(28, 14) + 1):
            top = canopy_top(f) - rail_u(f)
            arch.append((1e3 * rail_r(f) * math.cos(t), 1e3 * f, 1e3 * (rail_u(f) + top * math.sin(t))))
        a = np.array(arch)
        rows = []
        for df, shrink in ((w, 1.0), (w, 0.955), (-w, 0.955), (-w, 1.0)):
            q = a.copy()
            q[:, 0] *= shrink
            q[:, 2] = 1e3 * rail_u(f) + (q[:, 2] - 1e3 * rail_u(f)) * shrink
            q[:, 1] += df
            rows.append(q)
        add(grid(rows, "black", smooth_deg=30).facing((0, 0, 0)), 0.5)

    # Clear bubble (drawn separately, blended).
    nf, na = c.seg(26, 14), c.seg(24, 12)
    fs = 1.30 - (1.30 + 0.60) * (np.linspace(0, 1, nf + 1) ** 1.3)
    rows = []
    for f in fs:
        r, u0 = rail_r(f) - 0.002, rail_u(f) + 0.024
        top = max(canopy_top(f) - u0, 0.004)
        rows.append([(1e3 * r * math.cos(t), 1e3 * f, 1e3 * (u0 + top * math.sin(t) ** 0.92)) for t in np.linspace(0, math.pi, na + 1)])
    glass = grid(rows, "glass", smooth_deg=80).facing((0, 0, 0))
    c.plain["canopy_glass"] = (glass, m)


# --------------------------------------------------------------------------
# Assembly
# --------------------------------------------------------------------------
def _quad(self: Cockpit, name, m, w, h):
    self.plain.setdefault("quads", []).append((name, m, w, h))


Cockpit.quad = _quad


# What the data file says about controls that the real jet has elsewhere or not at all.
NOTES = {
    "battery": "The real MAIN PWR switch has a third stop, BATT, between OFF and MAIN.",
    "generator": "Not in the real jet, where MAIN PWR also connects the main generator. Place estimated.",
    "starter": "The real switch has START 1 and START 2; this one uses START 2.",
    "fuel_cutoff": "In the real jet the throttle itself goes past a stop to OFF, with a release on it. "
                   "Here the release is a latch behind the throttle.",
    "canopy_switch": "The real one is on the left side wall too. Exact place estimated.",
    "master_arm": "The real switch has SIMULATE below its middle; that stop is left out.",
    "fcs_mode": "DIGITAL BACKUP in the real jet, which keeps the control laws in a simpler form.",
    "lights_landing": "The real switch has the same three stops, LANDING / OFF / TAXI.",
    "caution_reset": "The MASTER CAUTION lamp is the button.",
    "weapon_mode": "The air-to-air key of the up-front control. The missile step button is on the stick.",
    "flare": "Stands for the dispense button on the left wall by the throttle. Exact place estimated.",
}


def build(high: bool, atlas_px) -> Cockpit:
    c = Cockpit(high, atlas_px)
    for step in (glare_shield, hud, eyebrows, icp, main_panel, left_aux, right_aux, left_console, right_console,
                 stick, throttle, pedals, tub, seat, canopy):
        step(c)
    # Combiner glass: boresight passes through its upper half.
    c.quad("hud_combiner", TO_BLENDER @ frame((0, 0.5865, -0.034), (1, 0, 0), (0, 0.18, 1)), 194, 188)
    return c


def flat_material(name, rgba, rough, blend=False) -> bpy.types.Material:
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Roughness"].default_value = rough
    bsdf.inputs["Metallic"].default_value = 0.0
    if blend:
        bsdf.inputs["Alpha"].default_value = rgba[3]
        mat.blend_method = "BLEND"
    return mat


def baked_material(name, maps) -> bpy.types.Material:
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    mat.use_backface_culling = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")

    def image(kind, space):
        t = nt.nodes.new("ShaderNodeTexImage")
        t.image = kit.to_blender(maps[kind], f"{name}_{kind}", space)
        return t.outputs[0]

    nt.links.new(image("albedo", "sRGB"), bsdf.inputs["Base Color"])
    bsdf.inputs["Roughness"].default_value = 0.65
    if "orm" in maps:
        sep = nt.nodes.new("ShaderNodeSeparateColor")
        nt.links.new(image("orm", "Non-Color"), sep.inputs[0])
        nt.links.new(sep.outputs[1], bsdf.inputs["Roughness"])
        nt.links.new(sep.outputs[2], bsdf.inputs["Metallic"])
    if "normal" in maps:
        nm = nt.nodes.new("ShaderNodeNormalMap")
        nt.links.new(image("normal", "Non-Color"), nm.inputs["Color"])
        nt.links.new(nm.outputs[0], bsdf.inputs["Normal"])
    return mat


def bake_maps(c: Cockpit, high: bool, preview: bool):
    """Bakes every pass; returns PIL images per atlas."""
    baker = kit.Baker(SURFACES, c.b.sheet.img, c.b.atlas_px)
    everything = [p for parts in c.b.nodes.values() for p in parts]
    ob = c.b.mesh("bake_source", everything, baker.mats, np.eye(4), True)
    kit.sky_world()
    spp = 2 if preview else 8
    t = time.time()

    def run(kind, div, samples):
        nonlocal t
        out = baker.bake(ob, kind, div, samples)
        print(f"[cockpit] baked {kind} in {time.time() - t:.0f} s", flush=True)
        t = time.time()
        return out

    albedo = run("albedo", 1, spp)
    light = run("light", 2 if high else 1, 12 if preview else 32)
    orm = run("orm", 2, spp // 2) if high else None
    normal = run("normal", 1, spp) if high else None
    maps = {}
    for atlas in c.b.atlas_px:
        # An open upward surface receives 1.0; interreflection is included.
        lit = np.clip(light[atlas][..., 0] / (0.35 if light[atlas][..., 0].max() < 0.6 else 1.0), 0.0, 1.0)
        if c.roofed:
            bright = max(float(np.percentile(lit[lit > 0.0], 90)), 1e-3)
            lit = 0.42 + 0.58 * np.clip(lit / bright, 0.0, 1.0) ** 0.6
        lit = kit.soften(lit, 1.1 if high else 0.8)
        col = albedo[atlas][..., :3]
        if c.roofed:
            # The light map ends at 1.0; the rest of the light off the walls goes here.
            col = np.clip(col * 1.6, 0.0, 0.85)
        if high:
            m = {"albedo": kit.to_pil(kit.quantise(kit.linear_to_srgb(col), 6))}
            packed = np.dstack([lit, orm[atlas][..., 1], orm[atlas][..., 2]])
            m["orm"] = kit.to_pil(kit.quantise(packed, 6))
            m["normal"] = kit.to_pil(quantise_normal(normal[atlas][..., :3]))
        else:
            # No shadow map on Potato: the light bake goes into the colour.
            shade = 0.16 + 0.84 * lit[..., None]
            m = {"albedo": kit.to_pil(kit.quantise(kit.linear_to_srgb(col * shade), 6))}
        maps[atlas] = m
    bpy.data.objects.remove(ob, do_unlink=True)
    return maps


def quantise_normal(n):
    q = np.round((np.clip(n, 0, 1) * 255.0 - 128.0) / 3.0) * 3.0 + 128.0
    return np.clip(q, 0, 255).astype(np.uint8)


def export(c: Cockpit, maps, out: Path) -> None:
    mats = {}
    for atlas in c.b.atlas_px:
        m = baked_material(f"mat_cockpit_{atlas}", maps[atlas])
        for s in SURFACES:
            mats[(atlas, s)] = m
    root = bpy.data.objects.new("cockpit_root", None)
    bpy.context.scene.collection.objects.link(root)

    def place(ob, m):
        ob.parent = root
        ob.matrix_world = Matrix(m.tolist())

    for name, parts in c.b.nodes.items():
        m = c.b.pivots.get(name, np.eye(4))
        place(c.b.mesh(name, parts, mats, np.linalg.inv(m), False), m)

    def simple(name, verts, uvs, faces, mat, m):
        me = bpy.data.meshes.new(name)
        me.from_pydata([tuple(v) for v in verts], [], faces)
        layer = me.uv_layers.new(name="UVMap")
        layer.data.foreach_set("uv", np.array([uvs[i] for f in faces for i in f], float).ravel())
        me.materials.append(mat)
        me.polygons.foreach_set("use_smooth", [True] * len(faces))
        me.update()
        ob = bpy.data.objects.new(name, me)
        bpy.context.scene.collection.objects.link(ob)
        place(ob, m)

    display = flat_material("mat_cockpit_display", (0.02, 0.05, 0.03, 1), 0.2)
    verts, uvs, faces = [], [], []
    for pts, uv in c.live_quads:
        k = len(verts)
        verts += pts
        uvs += uv
        faces += [(k, k + 1, k + 2), (k, k + 2, k + 3)]
    simple("indicators", verts, uvs, faces, display, np.eye(4))
    glass = flat_material("mat_hud_combiner", (0.16, 0.60, 0.40, 0.07 if c.hud_glass else 0.002), 0.05, True)
    for name, m, w, h in c.plain["quads"]:
        q = [(sx * w / 2 * MM, sy * h / 2 * MM, 0) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        simple(name, q, [(0, 0), (1, 0), (1, 1), (0, 1)], [(0, 1, 2), (0, 2, 3)], glass if name == "hud_combiner" else display, m)
    if c.high:
        clear = flat_material("mat_canopy_glass", (0.80, 0.86, 0.88, 0.04), 0.04, True)
        for name in ("canopy_glass", "windscreen_glass"):
            if name not in c.plain:
                continue
            part, m = c.plain[name]
            w = np.array(part.p).reshape(-1, 3) * MM
            w = np.c_[w, np.ones(len(w))] @ TO_BLENDER.T @ np.linalg.inv(m).T
            keys, index, inverse = np.unique(np.round(w[:, :3], 6), axis=0, return_index=True, return_inverse=True)
            faces = inverse.reshape(-1, 3).tolist()
            # Under a roof every pane is part of the windscreen, and none lifts.
            simple("windscreen_glass" if c.roofed else name, keys, [(0.0, 0.0)] * len(keys), faces, clear, m)
    eye = bpy.data.objects.new("eye_point_cockpit", None)
    bpy.context.scene.collection.objects.link(eye)
    place(eye, translate(*EYE))
    bpy.context.view_layer.update()
    pa.export_glb(out)


def main(name="f16c", make=None, script="cockpit_f16c.py", notes=None) -> None:
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out-dir", required=True, type=Path)
    ap.add_argument("--tier", choices=["high", "potato", "both"], default="both")
    ap.add_argument("--preview", action="store_true", help="half-size textures, few samples")
    ap.add_argument("--controls-only", action="store_true", help="only write cockpit_controls.ron")
    a = ap.parse_args(argv)
    a.out_dir.mkdir(parents=True, exist_ok=True)
    for tier in (["high", "potato"] if a.tier == "both" else [a.tier]):
        t0 = time.time()
        pa.clear_scene()
        high = tier == "high"
        px = (2048 if high else 1024) // (2 if a.preview else 1)
        c = (make or build)(high, {"panel": px, "tub": px})
        ctl.write(a.out_dir / "cockpit_controls.ron", script, c.controls.all, notes or NOTES)
        if a.controls_only:
            break
        density = c.b.pack()
        tris = c.b.triangles()
        extra = 2 * len(c.live_quads) + 2 * len(c.plain["quads"]) + (sum(len(c.plain[g][0].p) for g in ("canopy_glass", "windscreen_glass") if g in c.plain) if high else 0)
        print(f"[cockpit] {tier}: {sum(tris.values()) + extra} triangles, texels/mm {density}, geometry {time.time() - t0:.0f} s")
        print("[cockpit]", json.dumps(tris), flush=True)
        if a.preview:
            print("\n".join("[cockpit] " + row for row in c.b.biggest()))
        maps = bake_maps(c, high, a.preview)
        out = a.out_dir / f"{name}_cockpit_{tier}.glb"
        export(c, maps, out)
        s = pa.inspect_exported_glb(out)
        print(f"[cockpit] {out}: {s['triangles']} tris, {s['materials']} materials, {s['primitives_draw_calls']} draws, "
              f"{s['file_bytes'] // 1024} KB, {time.time() - t0:.0f} s total", flush=True)


if __name__ == "__main__":
    main()
