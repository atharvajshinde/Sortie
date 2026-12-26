#!/usr/bin/env python3
"""Builds the F-15C, F/A-18C and XF-15 Altair cockpits from the F-16C's kit (headless Blender 5.x).

All geometry, labels and textures are original and made by these scripts.

The main arrangement follows public descriptions of both cockpits. F-15C: radar
scope over the armament display on the left, warning scope and two columns of
engine gauges on the right. F/A-18C: two displays beside the up-front control, a
third with the compass below it, digital fuel display under the left one. Both
have a centre stick, two throttles and a windscreen bow with mirrors.
ESTIMATED: every size and position, colours, and most of the switches on the
side consoles. The tub, walls and seat are the F-16C's.

The XF-15 Altair is fictional. It has the F-15C's cockpit without anything that
aims, arms or fires, with test gear in its place and a data plate.

Usage:
  blender --background --python tools/blender/cockpit_twins.py -- \
      --jet f15c --out-dir assets/prepared/f15c --tier both [--preview]
"""

from __future__ import annotations

import math
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cockpit_f16c as f16
from cockpit_f16c import DIM, GREEN, MM, RED, TO_BLENDER, WHITE, Cockpit, Panel, Sub
from cockpit_kit import box, extrude, frame, grid, lathe, rotate, round_rect, translate, tube

# Rows of the main panel are given as distances below its top edge, in mm.
BELOW = 150.0
# Forward distance of the windscreen bow's feet, and how far its top leans back.
BOW_F, BOW_LEAN = 0.66, 0.20

DIAL = -150, 150
RPM = ("0", "", "20", "", "40", "", "60", "", "80", "", "100", "")
FTIT = ("2", "", "4", "", "6", "", "8", "", "10", "", "12")
NOZZLE = ("0", "20", "40", "60", "80", "100")
FUEL = ("0", "2", "4", "6", "8", "10", "12", "14")


def fill(s: Sub, *rows) -> None:
    """Spreads controls evenly over a panel, in one or two rows. A control is
    T(oggle), K(nob), G(uarded switch) or B(utton), its name, and its details.
    The name ends in `@` and the id of what it does (`cockpit_controls.py`)."""
    ys = (-6.0,) if len(rows) == 1 else (12.0, -28.0)
    for y, row in zip(ys, rows):
        step = s.w / len(row)
        for i, (kind, name, *more) in enumerate(row):
            x = -s.w / 2 + step * (i + 0.5)
            if kind == "T":
                up, down, pos = (*more, "", "", 1)[:3] if len(more) == 3 else ("ON", "OFF", more[0] if more else 1)
                s.toggle(x - 3, y, name, up, down, pos)
            elif kind == "K":
                s.knob(x, y, 8, 12, name, centre="centre" in more)
            elif kind == "G":
                s.guarded(x, y - 2, name, more[0] if more else "red")
            else:
                s.button(x, y, 13, 13, "", more[0] if more else "knob", 6, name)


# --------------------------------------------------------------------------
# Up-front controls under the HUD
# --------------------------------------------------------------------------
def up_front(c: Cockpit) -> Sub:
    p = Panel(c, frame((0, 0.505, -0.212), (1, 0, 0), (0, 0.34, 0.94)), 156, 104)
    p.put(extrude(round_rect(156, 104, 7, c.seg(4, 2)), 46, "black", 2.0), 0, 0, -46, decal=True)
    return Sub(p, 0, 0, 156, 104, -3.2, "Up-front control")


def screen_lip(c: Cockpit, s: Sub, x, y, w, h) -> None:
    """Raised edge round a small display."""
    for sx, sy, a, b in ((0, h / 2 + 2.5, w + 10, 5), (0, -h / 2 - 2.5, w + 10, 5), (-w / 2 - 2.5, 0, 5, h), (w / 2 + 2.5, 0, 5, h)):
        s.put(box(a, b, 5, "black", 1.2), x + sx, y + sy)


def data_screen(c: Cockpit, s: Sub, x, y) -> None:
    screen_lip(c, s, x, y, 113, 48)
    c.quad("ded", s.p.at(s.x + x, s.y + y, s.z + 1.0), 113, 48)


def eagle_up_front(c: Cockpit) -> None:
    s = up_front(c)
    data_screen(c, s, 0, 20)
    for sx in (-1, 1):
        for i in range(3):
            s.button(sx * 69, 37 - 17 * i, 11, 11, d=5, what=f"Up-front {'left' if sx < 0 else 'right'} key {i + 1}",
                     name=f"@ufc_{'left' if sx < 0 else 'right'}_{i + 1}")
    for i, lab in enumerate("1234567890"):
        s.button(-54 + 18 * (i % 7), -16 - 16 * (i // 7), 15, 13, f"{lab}@key_{lab}", d=5, size=5.0)
    for i, lab in enumerate(("CLR@key_clear", "SHF@key_shift", "MENU@key_menu", "I/P@iff_position")):
        s.button(0 + 18 * i, -32, 15, 13, lab, d=5, size=3.6)
    for x, lab in ((-68, "RADIO 1"), (68, "RADIO 2")):
        s.knob(x, -36, 6, 11, f"@radio_{lab[-1]}_volume", label=lab)
    s.text(0, -46, "RADIO 1                                   RADIO 2", 3.0)


def hornet_up_front(c: Cockpit) -> None:
    s = up_front(c)
    # Entry window, keypad, and the five option windows with their keys.
    s.put(box(62, 13, 1.6, "face", 0.5), -27, 40, density=0.5)
    for i, lab in enumerate(("1", "2\nN", "3", "4\nW", "5", "6\nE", "7", "8\nS", "9", "CLR", "0", "ENT")):
        ident = {"CLR": "clear", "ENT": "enter"}.get(lab, lab[0])
        s.button(-47 + 20 * (i % 3), 22 - 15 * (i // 3), 17, 12.5, f"{lab}@key_{ident}", d=6, size=4.0)
    for i in range(5):
        s.button(20, 39 - 14.5 * i, 9, 9, d=5, what=f"Option key {i + 1}", name=f"@ufc_option_{i + 1}")
        s.put(box(38, 11, 1.6, "face", 0.5), 47, 39 - 14.5 * i, key="option", density=0.5)
    for i, lab in enumerate(("A/P@ufc_autopilot", "IFF@ufc_iff", "TCN@ufc_tacan", "ILS@ufc_ils", "D/L@ufc_datalink", "BCN@ufc_beacon")):
        s.button(-37 + 15 * i, -41, 13, 10, lab, d=5, size=3.4)
    for x, lab in ((-67, "COM 1@radio_1_channel"), (67, "COM 2@radio_2_channel")):
        s.knob(x, -40, 6.5, 12, lab)
    s.knob(-69, 10, 5, 9, "HUD@hud_brightness", flutes=False, label="HUD SYM BRT")


# --------------------------------------------------------------------------
# Main panels
# --------------------------------------------------------------------------
def scope_ring(c: Cockpit, p: Panel, x, y, size=66.0) -> None:
    """Round warning scope with its bezel."""
    s = p.sub(x, y, 84, 84, mat="black")
    r = size / 2
    s.put(lathe([(r + 6, 0), (r + 5, 8), (r + 3, 9), (r - 0.5, 3)], c.seg(30, 16), "black"), 0, 0)
    c.quad("rwr", p.at(x, y, 3.2 + 2.6), size, size)


def speed_dial(s: Sub, x, y, d=54.0) -> None:
    s.dial(x, y, d, 0, 320, ("0", "1", "2", "3", "4", "5", "6", "7", "8"), 5, "KNOTS", "x100", 5.4)
    s.needle(x, y, "needle_airspeed", d * 0.36)


def height_dial(s: Sub, x, y, d=54.0) -> None:
    s.dial(x, y, d, 0, 360, ("0", "1", "2", "3", "4", "5", "6", "7", "8", "9", ""), 5, "", "", 5.4)
    s.digits(x, y + 9, 48, 21, 6, 2, lift=2.2)
    s.text(x, y - 9, "ALT  FT", 3.0, DIM)
    s.needle(x, y, "needle_altimeter", d * 0.36, z=5.2)


def clock(s: Sub, x, y, d=46.0) -> None:
    s.dial(x, y, d, 0, 360, ("12", "", "", "3", "", "", "6", "", "", "9", "", "", ""), 1, "", "ELAPSED", 4.8)
    s.needle(x, y, "needle_clock_min", d * 0.29)
    s.needle(x, y, "needle_clock_sec", d * 0.36, z=5.0, width=1.1, mat="yellow")


def data_plate(p: Panel, x, y) -> None:
    """The maker's plate, of bare metal with engraved letters."""
    s = p.sub(x, y, 98, 52, z=3.2, mat="metal", screws=False)
    p.d.rect(s.x, s.y, 96, 50, (196, 198, 196, 255), None, 0.7, 2)
    p.d.rect(s.x, s.y, 92, 46, None, PLATE_INK, 0.9, 2)
    s.text(0, 13, "SORTIE", 12.0, PLATE_INK)
    p.d.line([(s.x - 38, s.y + 4.5), (s.x + 38, s.y + 4.5)], PLATE_INK, 0.6)
    s.text(0, -3.5, "XF-15 ALTAIR", 9.0, PLATE_INK)
    s.text(0, -15, "No. 001", 7.5, PLATE_INK)
    for sx in (-1, 1):
        for sy in (-1, 1):
            s.screw(sx * 42.5, sy * 19.5)


PLATE_INK = (16, 17, 19, 255)


def test_panels(p: Panel, v) -> None:
    """Where the F-15C has its armament and countermeasures."""
    p.sub(-292, v(-76), 104, 80)
    data_plate(p, -292, v(-68))
    s = p.sub(-292, v(-160), 104, 80, "FIRE WARNING")
    fire_warning(s)
    s = p.sub(-292, v(-246), 104, 84, "TEST DATA")
    s.toggle(-34, 10, "RECORD@recorder_run", "ON", "OFF", -1)
    s.button(0, 10, 14, 13, "", "yellow", 6, "EVENT@recorder_event")
    s.knob(34, 12, 5.5, 10, "HUD BRT@hud_brightness")
    fill_low(s, "CHANNEL@recorder_channel", "RATE@recorder_rate")


def fire_warning(s: Sub) -> None:
    for x, lab in ((-32, "LEFT"), (0, "AMAD"), (32, "RIGHT")):
        s.lamp(x, 8, 1, 26, 13)
        s.text(x, -4, lab, 3.4)
    s.toggle(0, -22, "@fire_extinguisher", "DISCH", "TEST", 0, label="FIRE EXTINGUISHER", spring=True)


def eagle_arms(p: Panel, v) -> None:
    s = p.sub(-292, v(-76), 104, 80, "ARMAMENT")
    s.toggle(-34, 0, "MASTER@master_arm", "ARM", "SAFE", red=True, label="MASTER ARM")
    s.lamp(4, 6, 60, 24, 12)
    s.button(36, 7, 15, 15, "", "hazard", 7, "EMER JETT@jettison_emergency")
    s.button(4, -23, 14, 11, "WPN@weapon_mode", d=5, size=3.4, what="Weapon select")
    s.knob(34, -26, 5.5, 10, "HUD BRT@hud_brightness")
    s = p.sub(-292, v(-160), 104, 80, "FIRE WARNING")
    fire_warning(s)
    s = p.sub(-292, v(-246), 104, 84, "CMD")
    for x, cell, lab in ((-28, 53, "CHAFF"), (6, 54, "FLARE")):
        s.digits(x, 14, cell, 24, 11)
        s.text(x, 2, lab, 3.4)
    fill_low(s, "MODE@dispenser_mode", "DISP@dispenser_select")
    s.button(38, 10, 14, 13, "REL@flare", "yellow", 6, size=3.6, what="Flare release")


def eagle_panel(c: Cockpit, armed=True) -> None:
    p, fr = f16.panel_base(c)
    v = lambda y: y + BELOW

    f16.mfd(c, p, -172, v(-106), "mfd_L", 0.80)
    f16.mfd(c, p, -172, v(-238), "mfd_R", 0.80)

    if armed:
        eagle_arms(p, v)
    else:
        test_panels(p, v)

    scope_ring(c, p, 146, v(-76))
    s = p.sub(146, v(-172), 84, 100, "ACCEL / CLOCK", mat="black")
    clock(s, 0, -6, 64)
    s = p.sub(146, v(-256), 84, 64, mat="black", screws=False)
    s.dial(0, 0, 56, *DIAL, FUEL, 2, "FUEL", "LB x1000", 5.0)
    s.needle(0, 0, "needle_fuel_total", 20)

    # Two columns of engine gauges, left and right engine.
    for x, tail, side in ((230, "", "L"), (293, "_2", "R")):
        for y, title, labels, minor, node, bands in (
            (-66, "RPM", RPM, 2, "needle_rpm", ((110, 136, GREEN), (136, 150, RED))),
            (-127, "FTIT", FTIT, 2, "needle_ftit", ((90, 150, RED),)),
            (-188, "NOZ", NOZZLE, 5, "needle_nozzle", ()),
            (-249, "OIL", ("0", "2", "4", "6", "8", "10"), 5, None, ()),
        ):
            s = p.sub(x, v(y), 61, 59, screws=False)
            s.dial(0, 0, 53, *DIAL, labels, minor, title, side, bands=bands)
            if node:
                s.needle(0, 0, node + tail, 20)
            else:
                s.off_flag(0, -15)
                s.needle(0, 0, "", 20, angle=DIAL[0])

    q = f16.pedestal_base(c, fr)
    w = lambda y: y + 292.0
    s = q.sub(-48, w(-160), 92, 78, mat="black", screws=False)
    speed_dial(s, 0, 0, 70)
    s = q.sub(48, w(-160), 92, 78, mat="black", screws=False)
    height_dial(s, 0, 0, 70)
    s = q.sub(0, w(-254), 192, 104, mat="black", screws=False)
    f16.attitude(c, s)
    s.knob(43, -44, 5, 10, "@attitude_trim", flutes=False, label="Attitude indicator PITCH TRIM")
    tapes(c, s)
    s = q.sub(0, w(-380), 192, 140, mat="black", screws=False)
    f16.hsi(c, s, 0, 10)
    s.knob(-76, 24, 9, 12, "STEER@nav_source", ("NAV", "", "TCN", "", "ILS"))
    s.knob(76, 24, 9, 12, "FUEL QTY@fuel_gauge", ("FEED", "", "INT", "", "EXT"))


def tapes(c: Cockpit, s: Sub) -> None:
    """Angle of attack and vertical speed drums beside the attitude ball."""
    marks = [(d, str(d) if d % 5 == 0 else "", RED if d > 28 else WHITE) for d in range(-5, 36)]
    f16.drum(c, s, "aoa_drum", -76, 0, 34, 24, marks, 4.5, "AOA")
    marks = [(k / 2, str(abs(k) // 2) if k % 2 == 0 else "", WHITE) for k in range(-12, 13)]
    f16.drum(c, s, "vvi_drum", 76, 0, 34, 24, marks, 25.0, "VVI")


def fill_low(s: Sub, *knobs) -> None:
    for i, name in enumerate(knobs):
        s.knob(-22 + 44 * i, -23, 7, 11, name)


def hornet_panel(c: Cockpit) -> None:
    p, fr = f16.panel_base(c)
    v = lambda y: y + BELOW

    f16.mfd(c, p, -181, v(-120), "mfd_L")
    f16.mfd(c, p, 181, v(-120), "mfd_R")

    s = p.sub(-309, v(-78), 86, 84, "MASTER ARM")
    s.toggle(-24, -2, "@master_arm", "ARM", "SAFE", red=True, label="MASTER ARM")
    s.lamp(20, 14, 60, 24, 12)
    s.button(10, -10, 15, 14, "A/A@weapon_mode", d=6, size=4.6)
    s.button(29, -10, 15, 14, "A/G@mode_ground", d=6, size=4.6)
    s.text(18, -28, "MODE", 3.2, DIM)
    s = p.sub(-309, v(-164), 86, 84, "FIRE / JETT")
    s.lamp(-22, 14, 1, 26, 13)
    s.lamp(-22, -4, 2, 26, 13)
    s.button(20, 6, 18, 18, "", "hazard", 7, "EMER JETT@jettison_emergency")
    s.knob(-22, -26, 6, 10, "@jettison_select", label="SEL JETT")
    s.text(8, -28, "SEL JETT", 3.2)
    s = p.sub(-309, v(-250), 86, 84, "FLAP / LIGHTS")
    fill(s, (("T", "FLAP@flaps", "AUTO", "FULL", 1), ("T", "LIGHTS@lights_landing", "LDG", "TAXI", 0)), (("T", "BRAKE@anti_skid", "ANTI", "OFF", 1), ("T", "HOOK@hook", "UP", "DN", 1)))

    # Fuel and engine display: a screen with two counters beside it.
    s = p.sub(-181, v(-248), 164, 84, "FUEL / ENGINE", mat="black")
    data_screen(c, s, -20, -8)
    for y, cell, lab in ((12, 52, "TOTAL LB"), (-20, 51, "FLOW PPH")):
        s.digits(61, y, cell, 32, 11)
        s.text(61, y - 11, lab, 3.4)

    s = p.sub(181, v(-248), 164, 84, "STANDBY", mat="black", screws=False)
    speed_dial(s, -54, -6, 50)
    height_dial(s, 0, -6, 50)
    clock(s, 54, -6, 50)

    scope_ring(c, p, 309, v(-78))
    s = p.sub(309, v(-164), 84, 84, "HYD PRESS", screws=False)
    for x, lab in ((-20, "SYS 1"), (20, "SYS 2")):
        s.dial(x, -6, 37, *DIAL, ("0", "1", "2", "3", "4"), 2, lab, "PSI", 4.4)
        s.off_flag(x, -18)
        s.needle(x, -6, "", 13, angle=DIAL[0])
    s = p.sub(309, v(-250), 84, 84, "CMD / ECM")
    for x, cell, lab in ((-18, 53, "CHAFF"), (18, 54, "FLARE")):
        s.digits(x, 14, cell, 24, 11)
        s.text(x, 2, lab, 3.4)
    fill_low(s, "DISP@dispenser_mode", "ECM@jammer_mode")
    s.button(0, -27, 13, 12, "REL@flare", "yellow", 6, size=3.4, what="Flare release")

    q = f16.pedestal_base(c, fr)
    w = lambda y: y + 292.0
    # The third display shows the compass, so the card turns behind its glass.
    f16.mfd(c, q, 0, w(-192), None)
    s = Sub(q, 0, w(-192), 162, 162, 2.0)
    s.z = 4.0
    s.put(box(112, 112, 0.6, "face"), 0, 0, density=0.4)
    f16.compass_card(c, s, 0, 0)
    s = q.sub(0, w(-326), 192, 104, mat="black", screws=False)
    f16.attitude(c, s)
    tapes(c, s)
    s = q.sub(0, w(-428), 192, 88, "ECM / DISPENSER")
    fill(s, (("K", "XMIT@jammer_transmit"), ("K", "RCV@jammer_receive"), ("K", "STBY@jammer_standby"), ("T", "ALE@dispenser_power", 1), ("G", "AUX REL@weapon_aux_release", "black")))


# --------------------------------------------------------------------------
# Beside the knees, and the side consoles
# --------------------------------------------------------------------------
def left_aux(c: Cockpit, rows) -> None:
    p = Panel(c, f16.aux_frame(-1), 219, 142)
    p.put(box(219, 142, 40, "tub"), 0, 0, -40, density=0.4)
    for (title, *controls), y, h in zip(rows, (27, -43), (86, 52)):
        s = p.sub(-34, y, 149, h, title)
        fill(s, *controls)
    f16.gear_lever(c, p)


def right_aux(c: Cockpit, dials) -> None:
    p = Panel(c, f16.aux_frame(1), 219, 142)
    p.put(box(219, 142, 40, "tub"), 0, 0, -40, density=0.4)
    s = p.sub(-58, 24, 101, 92, "CAUTION")
    for i in range(24):
        s.lamp(-36 + 24 * (i % 4), 28 - 13 * (i // 4), 24 + i, 21.5, 10.5)
    # These are not simulated, so each shows its power-off flag.
    for (lab, unit, labels), (x, y) in zip(dials, ((25, 40), (80, 40), (25, -20), (80, -20))):
        s = p.sub(x, y, 53, 58, screws=False)
        s.dial(0, 0, 46, *DIAL, labels, 2, lab, unit, 5.0)
        s.off_flag(0, -14)
        s.needle(0, 0, "", 16, angle=DIAL[0])
    s = p.sub(-58, -46, 101, 44, screws=False)
    s.digits(-24, 4, 52, 34, 11)
    s.text(-24, -8, "FUEL LB", 3.4)
    s.digits(24, 4, 51, 34, 11)
    s.text(24, -8, "FLOW PPH", 3.4)


def left_console(c: Cockpit, near, wide, engines=2) -> None:
    p = Panel(c, frame((-0.3275, 0.025, -0.548), (1, 0, 0), (0, 1, 0)), 186, 772)
    p.put(box(186, 772, 60, "tub"), 0, 0, -60, density=0.4)
    s = p.sub(-52, 245, 80, 280, "THROTTLES" if engines == 2 else "THROTTLE")
    p.d.rect(s.x, s.y - 4, 30, 214, f16.BLACK, None, 0.5, 6)
    for x in (-17, 0, 17):
        s.put(box(3, 220, 5, "black", 1.0), x, -4, key="thrslot")
    for y, lab in ((-96, "OFF"), (-64, "IDLE"), (46, "MIL"), (92, "MAX")):
        s.text(-29, y, lab, 3.6)
        p.d.line([(s.x - 22, s.y + y), (s.x - 19, s.y + y)], WHITE, 0.8)
    s.knob(28, -122, 6, 10, "@throttle_friction", label="Throttle FRICTION")
    s.text(12, -122, "FRICTION", 2.8)
    if engines == 2:
        s.cutoff(24.5, -90, "fuel_cutoff", "Left throttle CUTOFF latch")
        s.cutoff(34, -90, "fuel_cutoff_2", "Right throttle CUTOFF latch")
    else:
        s.cutoff(29, -90, "fuel_cutoff", "Throttle CUTOFF latch")
    s.text(29, -71, "IDLE", 2.7, DIM)
    s.text(28, -108.5, "CUTOFF", 2.7, DIM)
    for (title, *rows), y in zip(near, (339, 243, 147)):
        fill(p.sub(41, y, 102, 94, title), *rows)
    for (title, *rows), y in zip(wide, (54, -36, -126, -216)):
        fill(p.sub(0, y, 184, 86, title), *rows)
    s = p.sub(0, -322, 184, 122, "ANTI-G")
    s.put(lathe([(20, 0), (20, 6), (13, 8), (12, 22), (0, 22)], c.seg(16, 8), "steel"), -40, -4)
    s.button(20, 0, 22, 22, "TEST@suit_test", "knob", 7, what="ANTI-G TEST")
    hose = f16.hose_points([(-0.367, -0.301, -0.525), (-0.36, -0.32, -0.44), (-0.27, -0.28, -0.42), (-0.205, -0.20, -0.52)], c.seg(8, 4))
    c.s(tube(hose, 11, c.seg(10, 6), "rubber"), density=0.7)


def oxygen_levers(s: Sub, x0, step) -> None:
    for i, (mat, lab, up, down) in enumerate((("red", "EMER", "emergency", "normal"), ("white", "100%", "100%", "normal"), ("metal", "SUPPLY", "on", "off"))):
        s.text(x0 + step * i, 28, lab, 3.4)
        s.lever(x0 + step * i, -4, mat, f"OXYGEN {lab}@oxygen_{('emergency', 'diluter', 'supply')[i]}", up, down)


def right_console(c: Cockpit, wide) -> None:
    p = Panel(c, frame((0.3275, 0.025, -0.548), (1, 0, 0), (0, 1, 0)), 186, 772)
    p.put(box(186, 772, 60, "tub"), 0, 0, -60, density=0.4)
    for (title, *rows), y in zip(wide, (337, 243, 149, 55, -39, -133)):
        fill(p.sub(0, y, 184, 90, title), *rows)
    s = p.sub(0, -232, 184, 100, "OXYGEN")
    s.dial(-58, -4, 50, *DIAL, ("0", "1", "2", "3", "4", "5"), 2, "PSI", "x100", 5.0)
    s.off_flag(-58, -18)
    s.needle(-58, -4, "", 18, angle=DIAL[0])
    oxygen_levers(s, -8, 36)
    s = p.sub(0, -334, 184, 98, "MAP CASE")
    s.put(extrude(round_rect(150, 58, 5, c.seg(3, 1)), 8, "black", 2.0), 0, -6)
    s.put(tube([(-20, -6, 8), (-20, -6, 18), (20, -6, 18), (20, -6, 8)], 3, c.seg(8, 5), "steel"), 0, 0)
    hose = f16.hose_points([(0.30, -0.34, -0.53), (0.27, -0.30, -0.40), (0.215, -0.20, -0.40), (0.14, -0.16, -0.46), (0.07, -0.13, -0.42)], c.seg(14, 5))
    rad = [14.0 + (1.6 if i % 2 else 0.0) for i in range(len(hose))] if c.high else 14.0
    c.s(tube(hose, rad, c.seg(12, 6), "rubber"), density=0.7)


LEFT_AUX = {
    "f15c": (("GEAR / BRAKES", (("T", "HOOK@hook", "UP", "DN", 1), ("T", "LIGHTS@lights_landing", "LDG", "TAXI", 0), ("T", "ANTI-SKID@anti_skid", 1), ("T", "HOLD BRK@parking_brake", -1))),
             ("TRIM", (("B", "T/O TRIM@trim_takeoff"), ("T", "RATIO@ratio_roll", "AUTO", "EMER", 1), ("T", "PITCH@ratio_pitch", "AUTO", "EMER", 1)))),
    "fa18c": (("STORES / BRAKES", (("B", "CTR@station_centre", "face"), ("B", "LI@station_left_inner", "face"), ("B", "RI@station_right_inner", "face"), ("B", "LO@station_left_outer", "face"), ("B", "RO@station_right_outer", "face")),
               (("T", "LAUNCH BAR@launch_bar", "RET", "EXT", 1), ("T", "PARK BRK@parking_brake", -1), ("T", "CANOPY@canopy_switch", "OPEN", "CLOSE", 0))),
              ("SELECT", (("T", "HOOK BYP@hook_bypass", "FIELD", "CV", 1), ("B", "BIT@fcs_test"), ("K", "BRT@lights_indexer")))),
}
RIGHT_DIALS = {
    "f15c": (("UTIL", "PSI x1000", ("0", "1", "2", "3", "4")), ("PC 1", "PSI x1000", ("0", "1", "2", "3", "4")),
             ("PC 2", "PSI x1000", ("0", "1", "2", "3", "4")), ("CABIN", "FT x1000", ("0", "10", "20", "30", "40", "50"))),
    "fa18c": (("BATT U", "VOLTS", ("16", "", "20", "", "24", "", "28")), ("BATT E", "VOLTS", ("16", "", "20", "", "24", "", "28")),
              ("CABIN", "FT x1000", ("0", "10", "20", "30", "40", "50")), ("BRAKE", "PSI x1000", ("0", "1", "2", "3", "4"))),
}
LEFT_CONSOLE = {
    "f15c": (
        (("CAS", (("T", "YAW@cas_yaw", "ON", "RESET", 1), ("T", "ROLL@cas_roll", "ON", "RESET", 1), ("T", "PITCH@cas_pitch", "ON", "RESET", 1)), (("B", "BIT@fcs_test"), ("G", "CAS@fcs_mode"))),
         ("FUEL", (("T", "WING@fuel_wing_tanks", "NORM", "STOP", 1), ("T", "CTR@fuel_centre_tank", "NORM", "STOP", 1)), (("T", "DUMP@fuel_dump", "NORM", "DUMP", 1), ("T", "SLIPWAY@air_refuel", "OPEN", "CLOSE", -1))),
         ("MISC", (("T", "SEAT ADJ@seat_height", "UP", "DN", 0), ("T", "FLY-UP@fly_up", 1)), (("T", "NOSE LT@lights_nose", 0), ("B", "LAMP@lamp_test")))),
        (("EXTERIOR LIGHTS", (("K", "POSITION@lights_exterior"), ("K", "FORMATION@lights_formation"), ("T", "ANTI-COLL@lights_strobe", 1), ("T", "VERT TAIL@lights_tail", 1))),
         ("RADAR", (("K", "POWER@radar_power"), ("K", "RANGE@radar_range"), ("K", "ELEV@radar_elevation"), ("K", "MODE@radar_mode"))),
         ("INTERCOM", (("K", "CREW@intercom_volume"), ("K", "MSL@missile_volume"), ("K", "TEWS@rwr_volume"), ("K", "ILS@ils_volume"), ("K", "TCN@tacan_volume"))),
         ("IFF", (("K", "MASTER@iff_master"), ("T", "MODE 1@iff_mode_1", 1), ("T", "MODE 3@iff_mode_3", 1), ("T", "MODE 4@iff_mode_4", 0), ("K", "REPLY@iff_reply")))),
    ),
    "fa18c": (
        (("FCS", (("K", "RUD TRIM@trim_yaw", "centre"), ("B", "RESET@fcs_reset")), (("G", "GAIN@fcs_mode", "black"), ("B", "T/O TRIM@trim_takeoff"))),
         ("FUEL", (("T", "PROBE@air_refuel", "EXT", "RET", -1), ("T", "WINGS@fuel_wing_tanks", "NORM", "INHIB", 1)), (("T", "CTR@fuel_centre_tank", "NORM", "STOP", 1), ("T", "DUMP@fuel_dump", -1))),
         ("START", (("T", "APU@apu", -1), ("T", "CRANK L@starter", -1), ("T", "CRANK R@starter_2", -1)), (("T", "ENG FUEL@engine_fuel", 1), ("B", "TEST@fire_test")))),
        (("EXTERIOR LIGHTS", (("K", "POSITION@lights_exterior"), ("K", "FORMATION@lights_formation"), ("T", "STROBE@lights_strobe", 1), ("T", "ID LT@lights_identification", -1))),
         ("VOLUME", (("K", "ICS@intercom_volume"), ("K", "RWR@rwr_volume"), ("K", "WPN@missile_volume"), ("K", "ILS@ils_volume"), ("K", "TCN@tacan_volume"))),
         ("COMM", (("T", "RELAY@radio_relay", -1), ("T", "G XMIT@guard_transmit", -1), ("K", "CRYPTO@secure_key"), ("T", "ILS@ils_power", 1))),
         ("OBOGS", (("T", "OBOGS@oxygen_generator", 1), ("K", "FLOW@oxygen_flow"), ("T", "MASTER@oxygen_master", 1)))),
    ),
}
RIGHT_CONSOLE = {
    "f15c": (
        ("ENGINE CONTROL", (("T", "L GEN@generator", 1), ("T", "R GEN@generator_2", 1), ("G", "L MASTER@engine_master"), ("G", "R MASTER@engine_master_2"), ("T", "L EEC@engine_control", 1), ("T", "R EEC@engine_control_2", 1)),
         (("T", "BATT@battery", 1), ("T", "JFS@apu", 1), ("T", "L START@starter", -1), ("T", "R START@starter_2", -1), ("T", "EMER GEN@emergency_generator", "AUTO", "MAN", 1), ("T", "EXT PWR@external_power", "NORM", "RESET", 1))),
        ("NAVIGATION", (("K", "INS@ins_mode"), ("K", "UPDATE@nav_update"), ("K", "WAYPOINT@nav_steerpoint"), ("B", "ENTER@nav_enter"))),
        ("AIR CONDITION", (("K", "TEMP@air_temperature"), ("K", "FLOW@air_flow"), ("K", "SOURCE@air_source"), ("T", "MODE@air_mode", "AUTO", "MAN", 1))),
        ("INTERIOR LIGHTS", (("K", "CONSOLE@lights_panel"), ("K", "INSTR@lights_instruments"), ("K", "FLOOD@lights_flood"), ("K", "WARN@lights_warning"), ("K", "CHART@lights_chart"))),
        ("ANTI-ICE", (("T", "PITOT@probe_heat", 1), ("T", "L ENG@anti_ice_engine", 0), ("T", "R ENG@anti_ice_engine_2", 0), ("T", "WINDSHLD@windshield_heat", -1))),
        ("TEWS", (("T", "RWR@rwr_power", 1), ("T", "ICS@jammer_power", -1), ("T", "EWWS@ew_warning", 1), ("K", "SET@jammer_set"))),
    ),
    "fa18c": (
        ("ELECTRICAL", (("T", "L GEN@generator", 1), ("T", "R GEN@generator_2", 1), ("T", "BATTERY@battery", 1), ("G", "GEN TIE@bus_tie", "black"))),
        ("ENVIRONMENT", (("K", "MODE@air_mode"), ("K", "TEMP@air_temperature"), ("K", "SUIT@suit_temperature"), ("T", "PRESS@cabin_pressure", "NORM", "DUMP", 1))),
        ("INTERIOR LIGHTS", (("K", "CONSOLE@lights_panel"), ("K", "INSTR@lights_instruments"), ("K", "FLOOD@lights_flood"), ("K", "WARN@lights_warning"), ("K", "CHART@lights_chart"))),
        ("SENSORS", (("T", "FLIR@sensor_power", 0), ("T", "LASER@laser_arm", -1), ("K", "RADAR@radar_power"), ("K", "INS@ins_mode"))),
        ("DEFOG / ANTI-ICE", (("K", "DEFOG@canopy_defog"), ("T", "WINDSHLD@windshield_heat", -1), ("T", "ENGINE@anti_ice_engine", -1), ("T", "PITOT@probe_heat", "AUTO", "ON", 1))),
        ("SECURE VOICE", (("K", "MODE@secure_mode"), ("K", "FILL@secure_fill"), ("K", "VOLUME@secure_volume"), ("G", "ZEROIZE@zeroize"))),
    ),
}


# --------------------------------------------------------------------------
# Controls, windscreen
# --------------------------------------------------------------------------
def throttles(c: Cockpit) -> None:
    """Two levers side by side; one node, as both engines run together."""
    m = f16.node_frame(c, "throttle", (-0.3795, 0.266, -0.745))

    def add(part, mm=None, key=None):
        c.b.add(part, m if mm is None else m @ mm, "throttle", "tub", key)

    n = c.seg(20, 10)
    secs = [(0, 0, -25, 16, 19, 0), (0, 0, -22, 20, 24, 0), (0, 1, -8, 21, 27, 0), (0, 1, 8, 21, 27, 0), (0, 0, 22, 20, 24, 0), (0, 0, 25, 16, 19, 0)]
    if not c.high:
        secs = secs[1:5]
    hat = lathe([(6, 0), (5, 4), (6, 6), (0, 8)], c.seg(12, 6), "knob")
    for side in (-1, 1):
        x = side * 0.0275
        add(box(8, 26, 62, "steel", 1.0), translate(side * 0.0085, 0, 0.182), "thrarm")
        add(tube([(side * 8.5, 0, 205), (side * 12, 0, 226), (side * 24, 0, 250)], 6, c.seg(8, 5), "steel"))
        hold = translate(x, 0.0, 0.262) @ rotate("Y", 90 - 6 * side)
        add(f16.grip(secs, n, "black", 2.9), hold)
        add(hat, hold @ translate(-0.017, -0.006, 0.0) @ rotate("Y", -90), "thrhat")
        for z in (-0.010, 0.010):
            add(lathe([(0, -4), (8, -4), (9, 0), (8, 4), (0, 4)], c.seg(12, 7), "knob", 40, 0.06 if c.high else 0),
                hold @ translate(0, 0.024, z), "thrwheel")
    add(box(10, 12, 6, "red", 1.2), translate(0.0525, -0.004, 0.268) @ rotate("Y", 90))


def windscreen(c: Cockpit, mirrors) -> None:
    """The fixed front of the canopy: its sill, and the bow with its mirrors."""
    fs = 1.318 - (1.318 - BOW_F) * (np.linspace(0, 1, c.seg(18, 9) + 1) ** 1.4)
    for side in (-1, 1):
        f16.rail(c, lambda part, density=0.7: c.s(part, density=density), fs, side)

    def bow(t, inset=0.0, shift=0.0):
        s = math.sin(t) ** 0.92
        f = BOW_F - BOW_LEAN * s
        u0 = f16.rail_u(BOW_F)
        return np.array([(f16.rail_r(BOW_F) - inset) * math.cos(t) * 1e3, (f + shift) * 1e3, (u0 + (f16.canopy_top(BOW_F - BOW_LEAN) - u0 - inset) * s) * 1e3])

    ts = np.linspace(0, math.pi, c.seg(36, 16) + 1)
    # Section: outer face against the glass, inner face towards the pilot.
    section = ((0.002, 0.020), (0.020, 0.013), (0.020, -0.013), (0.002, -0.020), (0.002, 0.020))
    for a, b in zip(section, section[1:]):
        rows = [[bow(t, *a) for t in ts], [bow(t, *b) for t in ts]]
        middle = sum(bow(math.pi / 2, *q) for q in section[:4]) / 4
        part = grid(rows, "black", smooth_deg=60)
        # Each strip faces away from the middle of the section.
        out = (bow(math.pi / 2, *a) + bow(math.pi / 2, *b)) / 2 - middle
        k = len(part.p) // 2
        tri = np.array(part.p[k])
        if np.dot(np.cross(tri[1] - tri[0], tri[2] - tri[0]), out) < 0:
            part = part.flip()
        c.s(part, density=0.7)
    for deg in mirrors:
        q = bow(math.radians(deg), 0.020, -0.014) * MM
        # A mirror faces the eye, turned a little to look past the shoulder.
        back = -q / np.linalg.norm(q)
        right = np.cross((0, 0, 1), back)
        right /= np.linalg.norm(right)
        up = np.cross(back, right)
        m = frame(q + back * 0.012 - up * 0.026, right, up)
        c.s(extrude(round_rect(104, 40, 9, c.seg(4, 2)), 13, "black", 3.0), m, density=0.6)
        c.s(extrude(round_rect(94, 31, 6, c.seg(4, 2)), 0.8, "metal"), m @ translate(0, 0, 0.0132), density=0.5)
        c.s(box(14, 30, 12, "steel", 2), m @ translate(0, 0.020, -0.006), key="mirrorarm", density=0.5)


# What the data files say about controls that the real jets have elsewhere or not at all.
STARTS = "In the real jet the engine starts when the finger lift on its throttle is raised. Switch and place estimated."
LATCHES = "In the real jet the throttles themselves go past a stop to OFF. Here each engine has a latch behind the levers."
NOTES = {
    "f15c": {
        "battery": "Not in the real jet, which starts from stored hydraulic pressure without a battery switch. Place estimated.",
        "generator": "Stands for both generators; R GEN beside it has no function yet.",
        "starter": STARTS,
        "starter_2": STARTS,
        "fuel_cutoff": LATCHES,
        "parking_brake": "The holding brake switch.",
        "canopy_switch": "The real jet has a handle under the right canopy sill. Shape and exact place estimated.",
        "fcs_mode": "The real jet has three CAS switches, for yaw, roll and pitch, and flies on its mechanical linkage "
                    "with them off. This guarded switch stands for all three; the cover is estimated.",
        "lights_exterior": "The real knob also sets the brightness.",
        "hud_brightness": "The real knob is on the HUD's own panel. Place estimated.",
        "caution_reset": "The MASTER CAUTION lamp is the button.",
        "weapon_mode": "In the real jet a switch on the throttle selects the weapon. Place estimated.",
        "flare": "In the real jet a switch on the throttle releases countermeasures. Place estimated.",
        "osb_L_1": "`osb_L_*` are round the radar scope and `osb_R_*` round the armament display below it; both "
                   "are on the left of the panel. The real radar scope has no such keys.",
    },
    "fa18c": {
        "generator": "Stands for both generators; R GEN beside it has no function yet.",
        "starter": "The real jet has one ENG CRANK switch with the stops L, OFF and R; here it is two.",
        "starter_2": "See `starter`.",
        "fuel_cutoff": LATCHES,
        "parking_brake": "In the real jet a handle on the left, pulled and turned.",
        "hook": "In the real jet a handle on the right of the main panel.",
        "canopy_switch": "The real switch is under the right canopy sill.",
        "fcs_mode": "The guarded GAIN switch, NORM and ORIDE in the real jet, which fixes the gains of the control laws.",
        "lights_exterior": "The real knob also sets the brightness.",
        "lights_landing": "The real switch has only ON and OFF, for one lamp.",
        "hud_brightness": "The real knob is on the HUD's own panel below the up-front control. Place estimated.",
        "caution_reset": "The MASTER CAUTION lamp is the button.",
        "weapon_mode": "The A/A master mode button. In the real jet the switch on the stick also selects the weapon.",
        "flare": "In the real jet a switch on the throttle releases countermeasures. Place estimated.",
    },
}


# The Altair keeps the F-15C's cockpit, but for what aims, arms or listens for weapons.
def altair() -> None:
    LEFT_AUX["xf15"], RIGHT_DIALS["xf15"] = LEFT_AUX["f15c"], RIGHT_DIALS["f15c"]
    near, wide = LEFT_CONSOLE["f15c"]
    lights, _radar, _intercom, _iff = wide
    LEFT_CONSOLE["xf15"] = (near, (
        lights,
        ("TELEMETRY", (("T", "LINK@telemetry_power", 1), ("K", "POWER@telemetry_level"), ("K", "CHANNEL@telemetry_channel"), ("T", "STRAIN@telemetry_strain", 1))),
        ("INTERCOM", (("K", "TOWER@tower_volume"), ("K", "CHASE@chase_volume"), ("K", "TONE@warning_volume"), ("K", "ILS@ils_volume"), ("K", "TCN@tacan_volume"))),
        ("IFF", (("K", "MASTER@iff_master"), ("T", "MODE 1@iff_mode_1", 1), ("T", "MODE 3@iff_mode_3", 1), ("K", "REPLY@iff_reply"))),
    ))
    RIGHT_CONSOLE["xf15"] = (*RIGHT_CONSOLE["f15c"][:-1], ("CAMERAS", (("T", "NOZZLE@camera_nozzle", 1), ("T", "CANARD@camera_canard", 1), ("T", "TAIL@camera_tail", 1), ("K", "SPEED@camera_rate"))))
    NOTES["xf15"] = {k: v.replace("the real jet", "the F-15C").replace("real jet", "F-15C") for k, v in NOTES["f15c"].items() if k not in ("weapon_mode", "flare", "osb_L_1")}


altair()


def build(jet: str):
    def make(high: bool, atlas_px) -> Cockpit:
        c = Cockpit(high, atlas_px)
        eagle, armed = jet != "fa18c", jet != "xf15"
        f16.glare_shield(c)
        f16.hud(c, () if eagle else ((-1, (9, 10, 11)),))
        f16.eyebrows(c, armed)
        (eagle_up_front if eagle else hornet_up_front)(c)
        eagle_panel(c, armed) if eagle else hornet_panel(c)
        left_aux(c, LEFT_AUX[jet])
        right_aux(c, RIGHT_DIALS[jet])
        left_console(c, *LEFT_CONSOLE[jet])
        right_console(c, RIGHT_CONSOLE[jet])
        f16.stick(c, (0.0, 0.405, -0.870), 0.235)
        throttles(c)
        f16.pedals(c)
        f16.tub(c)
        f16.seat(c)
        if eagle:
            s = f16.wall_box(c, 1, 0.275, 50, "CANOPY")
            s.toggle(-3, -5, "@canopy_switch", "OPEN", "CLOSE", label="CANOPY")
        f16.canopy(c, BOW_F - 0.01)
        windscreen(c, (38, 90, 142) if eagle else (38, 142))
        c.quad("hud_combiner", TO_BLENDER @ frame((0, 0.5865, -0.034), (1, 0, 0), (0, 0.18, 1)), 194, 188)
        return c

    return make


if __name__ == "__main__":
    i = sys.argv.index("--jet")
    chosen = sys.argv[i + 1]
    del sys.argv[i:i + 2]
    f16.main(chosen, build(chosen), "cockpit_twins.py", NOTES[chosen])
