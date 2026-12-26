#!/usr/bin/env python3
"""Builds the F-22A and F-35A cockpits from the other jets' kit (headless Blender 5.x).

All geometry, labels and textures are original and made by these scripts.

The main arrangement follows public descriptions. F-22A: a HUD, a keypad under
it between two small displays, one large display in the middle with one on each
side and one below, a stick on the right console and two throttles. F-35A: one
panel-wide display, a small standby instrument below it, a stick on the right
console, one throttle and no HUD: the flight symbols are in the helmet.
ESTIMATED: every size and position, colours, and most of the switches. The
tub, walls and seat are the F-16C's.

Usage:
  blender --background --python tools/blender/cockpit_stealth.py -- \
      --jet f22a --out-dir assets/prepared/f22a --tier both [--preview]
"""

from __future__ import annotations

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cockpit_f16c as f16
import cockpit_twins as tw
from cockpit_f16c import DIM, TO_BLENDER, Cockpit, Panel, Sub
from cockpit_kit import box, extrude, frame, lathe, rotate, round_rect, translate, tube
from cockpit_twins import BELOW, fill, fill_low

LINE = (38, 74, 84, 255)
SOFT = (120, 170, 178, 255)


# --------------------------------------------------------------------------
# F-22A
# --------------------------------------------------------------------------
def raptor_keys(c: Cockpit) -> None:
    """The keypad under the HUD."""
    p = Panel(c, frame((0, 0.505, -0.190), (1, 0, 0), (0, 0.34, 0.94)), 156, 62)
    p.put(extrude(round_rect(156, 62, 7, c.seg(4, 2)), 46, "black", 2.0), 0, 0, -46, decal=True)
    s = Sub(p, 0, 0, 156, 62, -3.2, "Up-front keypad")
    for i, lab in enumerate("1234567890"):
        s.button(-52 + 18 * (i % 5), 18 - 15 * (i // 5), 15, 12, f"{lab}@key_{lab}", d=5, size=5.0)
    for i, lab in enumerate(("COM@ufc_com_1", "NAV@ufc_nav", "TCN@ufc_tacan", "ILS@ufc_ils", "IFF@ufc_iff")):
        s.button(-52 + 18 * i, -14, 15, 10, lab, d=5, size=3.4)
    for y, lab in ((18, "ENT@key_enter"), (3, "CLR@key_clear")):
        s.button(41, y, 15, 12, lab, d=5, size=3.6)
    s.knob(63, 8, 6.5, 11, "BRT@hud_brightness", label="HUD BRT")
    s.button(63, -16, 14, 10, "", "yellow", 5, what="Yellow key", name="@ufc_emergency")


def raptor_panel(c: Cockpit) -> None:
    p, fr = f16.panel_base(c)
    v = lambda y: y + BELOW

    # The middle display is the largest; the right one shows the threats.
    f16.mfd(c, p, 0, v(-176), "mfd_R", 1.28)
    f16.mfd(c, p, -198, v(-190), "mfd_L", 1.10)
    f16.mfd(c, p, 198, v(-190), None, 1.10, "Threat")
    c.quad("rwr", p.at(198, v(-190), 7.8), 121, 121)

    # Two small displays above them.
    s = p.sub(-172, v(-62), 134, 72, mat="black")
    tw.data_screen(c, s, 0, 2)
    s = p.sub(172, v(-62), 134, 72, mat="black")
    s.put(box(118, 54, 1.6, "face", 0.5), 0, 2, density=0.5)
    for x, cell, lab in ((-38, 52, "FUEL LB"), (0, 51, "FLOW PPH")):
        s.digits(x, 14, cell, 32, 11)
        s.text(x, 3, lab, 3.4)
    for x, cell, lab in ((-38, 53, "CHAFF"), (0, 54, "FLARE")):
        s.digits(x, -8, cell, 24, 10)
        s.text(x, -18, lab, 3.4)
    for y, cell in ((17, 1), (4, 2), (-9, 3)):
        s.lamp(39, y, cell, 26, 10)

    s = p.sub(-313, v(-118), 68, 84, "MASTER ARM")
    s.toggle(-14, -4, "@master_arm", "ARM", "SAFE", red=True, label="MASTER ARM")
    s.lamp(16, 16, 60, 24, 12)
    s.button(16, -9, 15, 13, "", "hazard", 7, "JETT@jettison_emergency")
    s.button(15, -28, 14, 10, "WPN@weapon_mode", d=5, size=3.4, what="Weapon select")
    s = p.sub(-313, v(-214), 68, 96, "FIRE")
    s.lamp(-16, 20, 1, 24, 13)
    s.lamp(16, 20, 2, 24, 13)
    s.toggle(0, -20, "@fire_extinguisher", "DISCH", "TEST", 0, label="FIRE EXTINGUISHER", spring=True)
    s = p.sub(313, v(-118), 68, 84, "WPN BAY")
    s.toggle(-15, -4, "SIDE@bay_side", "AUTO", "SHUT", 1)
    s.toggle(15, -4, "MAIN@bay_main", "AUTO", "SHUT", 1)
    s = p.sub(313, v(-214), 68, 96, "CMD")
    s.knob(-10, 14, 8, 11, "MODE@dispenser_mode")
    s.knob(-10, -26, 7, 11, "JMR@jammer_mode")
    s.button(20, -6, 13, 13, "REL@flare", "yellow", 6, size=3.4, what="Flare release")

    # The fourth display holds the compass, so its card turns behind the glass.
    q = Panel(c, fr(-396, 20), 198, 194)
    q.put(extrude(round_rect(198, 194, 8, c.seg(3, 1)), 190, "grey", 2.0), 0, 0, -190, density=0.6)
    f16.mfd(c, q, 0, 0, None, 1.10)
    s = Sub(q, 0, 0, 178, 178, 0.8)
    s.put(box(122, 122, 0.6, "face"), 0, 0, density=0.4)
    f16.compass_card(c, s, 0, 0)


# --------------------------------------------------------------------------
# F-35A
# --------------------------------------------------------------------------
# What the fixed keys on the glass call up.
TOUCH_PAGES = {"FCR": "page_radar", "TSD": "page_map", "SMS": "page_stores", "ASR": "page_ground", "DAS": "page_cameras", "EW": "page_threats"}


def touch_key(s: Sub, x, y, w, h, text, what, ident) -> None:
    """Key drawn on the glass, `x` and `y` in the panel's millimetres: a thin
    pane that gives a little when touched."""
    s.p.d.rect(x, y, w, h, (10, 20, 24, 255), LINE, 0.6, min(2, h / 4))
    s.button(x - s.x, y - s.y, w, h, f"{text}@{ident}", "face", 0.7, size=min(4.2, h * 0.55), what=what)


def lightning_panel(c: Cockpit) -> None:
    p, fr = f16.panel_base(c)
    y0 = BELOW - 138
    w, h = 508, 203
    # One sheet of glass in a thin frame.
    s = Sub(p, 0, y0, w, h, -3.2)
    s.put(extrude(round_rect(w + 18, h + 18, 9, c.seg(4, 2)), 9, "black", 2.0), 0, 0)
    s.put(box(w, h, 0.8, "face"), 0, 0, 9, decal=True, density=1.0)
    a = p.d
    a.rect(0, y0, w - 4, h - 4, (4, 8, 10, 255), LINE, 0.6, 3)
    top = y0 + h / 2
    a.line([(-w / 2 + 4, top - 27), (w / 2 - 4, top - 27)], LINE, 0.7)
    for x in (-172, 0, 172):
        a.line([(x, top - 27), (x, top - h + 4)], LINE, 0.7)
    s.z = 10.0

    def number(x, y, cell, wide, name):
        # The live windows lie flush in the glass, without a housing.
        c.live(p.at(x, y, 10.3), wide, 11, cell)
        a.text(x, y - 9, name, 3.2, SOFT)

    # Strip along the top: what the pilot must always see.
    for x, cell, wide, name in ((-222, 52, 34, "FUEL LB"), (-174, 51, 34, "FLOW PPH"), (-132, 53, 24, "CHAFF"), (-98, 54, 24, "FLARE")):
        number(x, top - 11, cell, wide, name)
    for i, cell in enumerate((60, 0, 1, 2, 3, 4)):
        c.live(p.at(-58 + 32 * i, top - 14, 10.3), 28, 13, cell)
    for x, cell, name in ((150, 17, "LEFT"), (178, 16, "NOSE"), (206, 18, "RIGHT")):
        c.live(p.at(x, top - 11, 10.3), 18, 10, cell)
        a.text(x, top - 20, name, 3.0, SOFT)
    a.text(235, top - 15, "GEAR", 3.6, SOFT)

    mid = top - 27 - 85
    c.quad("mfd_L", p.at(-86, mid, 10.4), 164, 164)
    c.quad("mfd_R", p.at(86, mid, 10.4), 164, 164)
    a.text(-213, top - 35, "FLIGHT DATA", 3.6, SOFT)
    c.quad("ded", p.at(-213, top - 62, 10.4), 74, 32)
    a.text(213, top - 35, "THREATS", 3.6, SOFT)
    c.quad("rwr", p.at(213, top - 80, 10.4), 76, 76)
    # Warnings under the flight data; fixed soft keys along the bottom.
    for i in range(12):
        c.live(p.at(-239 + 26 * (i % 3), top - 92 - 13 * (i // 3), 10.3), 24, 11, 24 + i)
    for side in (-1, 1):
        for i, lab in enumerate(("FCR", "TSD", "SMS") if side < 0 else ("ASR", "DAS", "EW")):
            x = side * 213 + 26 * (i - 1)
            touch_key(s, x, top - h + 16, 23, 14, lab, f"Touch key {lab}", TOUCH_PAGES[lab])
    # The strip under each display answers to its number, like the keys round
    # the displays of the other jets.
    for side, key in ((-1, "L"), (1, "R")):
        for i in range(5):
            name = "Left" if side < 0 else "Right"
            touch_key(s, side * 86 + 32 * (i - 2), top - 198, 29, 6.4, str(i + 1), f"{name} display, touch key {i + 1}", f"osb_{key}_{i + 1}")
    for x in (188, 213, 238):
        a.rect(x, top - 140, 22, 22, (8, 16, 20, 255), LINE, 0.5, 2)
        a.line([(x - 7, top - 140), (x + 7, top - 140)], DIM, 0.5)

    s = p.sub(-312, BELOW - 92, 72, 84, "MASTER ARM")
    s.toggle(-15, -4, "@master_arm", "ARM", "SAFE", red=True, label="MASTER ARM")
    s.lamp(17, 16, 60, 24, 12)
    s.button(17, -9, 15, 13, "", "hazard", 7, "JETT@jettison_emergency")
    s.button(16, -28, 14, 10, "WPN@weapon_mode", d=5, size=3.4, what="Weapon select")
    s = p.sub(-312, BELOW - 188, 72, 96, "FIRE")
    s.lamp(0, 20, 1, 30, 14)
    s.toggle(-14, -20, "@fire_extinguisher", "DISCH", "TEST", 0, label="FIRE EXTINGUISHER", spring=True)
    s.button(18, -20, 13, 13, "", "knob", 6, "CAUT RST@caution_reset")
    s = p.sub(312, BELOW - 92, 72, 84, "WPN BAY")
    s.toggle(-15, -4, "@bay_main", "AUTO", "SHUT", 1, label="WPN BAY")
    s.button(18, -6, 14, 13, "REL@flare", "yellow", 6, size=3.4, name="FLARE", what="Flare release")
    s = p.sub(312, BELOW - 188, 72, 96, "HELMET")
    s.knob(0, 14, 8, 11, "BRT@hud_brightness", label="HELMET BRT")
    s.toggle(0, -26, "@helmet_power", "ON", "OFF", 1, label="HELMET")

    q = Panel(c, fr(-364, 20), 198, 222)
    q.put(extrude(round_rect(198, 222, 8, c.seg(3, 1)), 190, "grey", 2.0), 0, 0, -190, density=0.6)
    s = q.sub(0, 52, 192, 104, mat="black", screws=False)
    f16.attitude(c, s)
    tw.tapes(c, s)
    s = q.sub(-48, -54, 92, 96, mat="black", screws=False)
    tw.speed_dial(s, 0, 0, 76)
    s = q.sub(48, -54, 92, 96, mat="black", screws=False)
    tw.height_dial(s, 0, 0, 76)


def coaming_middle(c: Cockpit) -> None:
    """Closes the cover in the middle, where the other jets have their HUD."""
    r = np.linspace(-0.094, 0.094, c.seg(9, 5))
    path = [(1e3 * x, 497, 1e3 * f16.deck_u(x, 0.5) - 8.5) for x in r]
    c.s(tube(path, 9.0, c.seg(10, 6), "coaming"), density=0.9)
    c.s(box(190, 30, 22, "black", 2), translate(0, 0.530, -0.184), density=0.5)


# --------------------------------------------------------------------------
# Beside the knees, and the side consoles
# --------------------------------------------------------------------------
def right_aux(c: Cockpit, right) -> None:
    p = Panel(c, f16.aux_frame(1), 219, 142)
    p.put(box(219, 142, 40, "tub"), 0, 0, -40, density=0.4)
    s = p.sub(-54, 0, 105, 138, "CAUTION")
    for i in range(24):
        s.lamp(-37 + 24.6 * (i % 4), 46 - 18 * (i // 4), 24 + i, 22, 13)
    for (title, *rows), y in zip(right, (36, -36)):
        fill(p.sub(54, y, 105, 68, title), *rows)


def right_console(c: Cockpit, wide) -> None:
    """The stick's own block in front, then the switches behind the elbow."""
    p = Panel(c, frame((0.3275, 0.025, -0.548), (1, 0, 0), (0, 1, 0)), 186, 772)
    p.put(box(186, 772, 60, "tub"), 0, 0, -60, density=0.4)
    s = p.sub(0, 290, 184, 180, mat="black")
    s.put(lathe([(46, 0), (45, 3), (38, 5), (0, 5)], c.seg(24, 12), "rubber"), 50, 3)
    fill_low(Sub(p, -52, 262, 80, 90), "STICK@stick_force", "HAND@hand_rest")
    s.text(-52, 60, "SIDE STICK", 4.0)
    s.button(-68, 34, 16, 16, "", "knob", 6, "OVRD@limiter_override")
    s.button(-36, 34, 16, 16, "", "yellow", 6, "RECOVER@auto_recover")
    # Padded rest for the forearm.
    s.put(extrude(round_rect(78, 150, 14, c.seg(5, 2)), 26, "coaming", 8.0), 50, -176)
    for (title, *rows), y in zip(wide[:2], (150, 60)):
        fill(p.sub(-48, y, 88, 86, title), *rows)
    for (title, *rows), y in zip(wide[2:], (-40, -132)):
        fill(p.sub(0, y, 184, 88, title), *rows)
    s = p.sub(0, -230, 184, 100, "OXYGEN")
    tw.oxygen_levers(s, -48, 48)
    s = p.sub(0, -334, 184, 98, "STOWAGE")
    s.put(extrude(round_rect(150, 58, 5, c.seg(3, 1)), 8, "black", 2.0), 0, -6)
    s.put(tube([(-20, -6, 8), (-20, -6, 18), (20, -6, 18), (20, -6, 8)], 3, c.seg(8, 5), "steel"), 0, 0)
    hose = f16.hose_points([(0.30, -0.34, -0.53), (0.27, -0.30, -0.40), (0.215, -0.20, -0.40), (0.14, -0.16, -0.46), (0.07, -0.13, -0.42)], c.seg(14, 5))
    rad = [14.0 + (1.6 if i % 2 else 0.0) for i in range(len(hose))] if c.high else 14.0
    c.s(tube(hose, rad, c.seg(12, 6), "rubber"), density=0.7)


LEFT_AUX = {
    "f22a": (("GEAR / BRAKES", (("T", "LIGHTS@lights_landing", "LDG", "TAXI", 0), ("T", "ANTI-SKID@anti_skid", 1), ("T", "PARK@parking_brake", -1), ("T", "HOOK@hook", "UP", "DN", 1))),
             ("STORES", (("B", "SEL JETT@jettison_select"), ("T", "AIR REFUEL@air_refuel", "OPEN", "CLOSE", -1)))),
    "f35a": (("GEAR / BRAKES", (("T", "LIGHTS@lights_landing", "LDG", "TAXI", 0), ("T", "PARK@parking_brake", -1), ("G", "HOOK@hook", "black"))),
             ("STORES", (("B", "SEL JETT@jettison_select"), ("T", "AIR REFUEL@air_refuel", "OPEN", "CLOSE", -1)))),
}
RIGHT_AUX = {
    "f22a": (("ENGINES", (("T", "L START@starter", "RUN", "OFF", -1), ("T", "R START@starter_2", "RUN", "OFF", -1), ("T", "APU@apu", "RUN", "OFF", -1))),
             ("POWER", (("T", "BATT@battery", 1), ("T", "L GEN@generator", 1), ("T", "R GEN@generator_2", 1)))),
    "f35a": (("ENGINE", (("T", "MASTER@engine_master", 1), ("T", "START@starter", "RUN", "OFF", -1))),
             ("POWER", (("T", "BATT@battery", 1), ("T", "GEN@generator", 1), ("T", "IPP@apu", "AUTO", "OFF", 1)))),
}
LEFT_CONSOLE = {
    "f22a": (
        (("FLIGHT", (("B", "BIT@fcs_test"), ("T", "VECTOR@thrust_vectoring", "AUTO", "OFF", 1)), (("K", "YAW TRIM@trim_yaw", "centre"), ("G", "FLCS@fcs_mode"), ("B", "RESET@fcs_reset"))),
         ("FUEL", (("T", "TANKS@fuel_transfer", "AUTO", "STOP", 1), ("T", "DUMP@fuel_dump", -1))),
         ("SEAT", (("T", "SEAT ADJ@seat_height", "UP", "DN", 0), ("T", "SUIT@suit_supply", 1)))),
        (("EXTERIOR LIGHTS", (("K", "POSITION@lights_exterior"), ("K", "FORMATION@lights_formation"), ("T", "ANTI-COLL@lights_strobe", 1), ("T", "REFUEL@lights_refuel", -1))),
         ("VOLUME", (("K", "RADIO 1@radio_1_volume"), ("K", "RADIO 2@radio_2_volume"), ("K", "MSL@missile_volume"), ("K", "WARN@warning_volume"))),
         ("COMM", (("T", "GUARD@guard_receiver", 1), ("T", "SECURE@secure_mode", -1), ("K", "LINK@datalink_mode"))),
         ("EMISSION", (("T", "RADAR@radar_transmit", 1), ("T", "RADIO@radio_transmit", 1), ("K", "LEVEL@emission_level")))),
    ),
    "f35a": (
        (("FLIGHT", (("B", "BIT@fcs_test"), ("G", "FLCS@fcs_mode"), ("B", "RESET@fcs_reset"))),
         ("FUEL", (("T", "TANKS@fuel_transfer", "AUTO", "STOP", 1), ("T", "DUMP@fuel_dump", -1))),
         ("SEAT", (("T", "SEAT ADJ@seat_height", "UP", "DN", 0), ("T", "SUIT@suit_supply", 1)))),
        (("EXTERIOR LIGHTS", (("K", "POSITION@lights_exterior"), ("K", "FORMATION@lights_formation"), ("T", "ANTI-COLL@lights_strobe", 1))),
         ("VOLUME", (("K", "MASTER@master_volume"), ("K", "VOICE@voice_volume"), ("K", "MSL@missile_volume"))),
         ("COMM", (("T", "GUARD@guard_receiver", 1), ("T", "SECURE@secure_mode", -1))),
         ("EMISSION", (("T", "RADAR@radar_transmit", 1), ("K", "LEVEL@emission_level")))),
    ),
}
RIGHT_CONSOLE = {
    "f22a": (
        ("LIGHTS", (("K", "PANEL@lights_panel"), ("K", "FLOOD@lights_flood"))),
        ("AIR", (("K", "TEMP@air_temperature"), ("K", "FLOW@air_flow"))),
        ("INTERIOR LIGHTS", (("K", "CONSOLE@lights_console"), ("K", "DISPLAY@lights_displays"), ("K", "WARN@lights_warning"), ("K", "KEYS@lights_keys"))),
        ("ANTI-ICE / DATA", (("T", "PROBES@probe_heat", 1), ("T", "ENGINES@anti_ice_engine", 0), ("G", "ZEROIZE@zeroize"), ("B", "LOAD@data_load"))),
    ),
    "f35a": (
        ("LIGHTS", (("K", "PANEL@lights_panel"), ("K", "FLOOD@lights_flood"))),
        ("AIR", (("K", "TEMP@air_temperature"), ("K", "FLOW@air_flow"))),
        ("HELMET / DISPLAY", (("K", "PANEL@lights_displays"), ("K", "HELMET@helmet_camera_brightness"), ("T", "NIGHT@helmet_camera", -1))),
        ("ANTI-ICE / DATA", (("T", "ENGINE@anti_ice_engine", 0), ("G", "ZEROIZE@zeroize"), ("B", "LOAD@data_load"))),
    ),
}


# Little is published about the switches of these two jets, so nearly every place
# is an estimate; the notes in the data files say what is known to differ.
NOTES = {
    "f22a": {
        "battery": "Place estimated, like every switch of this jet without a note.",
        "generator": "Stands for both generators; R GEN beside it has no function yet.",
        "starter": "In the real jet the start is automatic once the throttle is at idle. Switch estimated.",
        "starter_2": "See `starter`.",
        "fuel_cutoff": tw.LATCHES,
        "fcs_mode": "Not known in the real jet. Switch and place estimated.",
        "caution_reset": "The MASTER CAUTION lamp is the button.",
        "weapon_mode": "In the real jet a switch on the stick or throttle. Place estimated.",
        "flare": "In the real jet a switch on the throttle. Place estimated.",
        "osb_R_1": "`osb_R_*` are round the large middle display, the node `mfd_R`. The keys of the right-hand "
                   "display, which shows the threats, have no function yet.",
    },
    "f35a": {
        "battery": "Place estimated, like every switch of this jet without a note.",
        "starter": "The real jet has one start switch and does the rest itself.",
        "fuel_cutoff": "In the real jet the throttle has no shut-off stop that is published. Latch and place estimated.",
        "hook": "Guarded here. The real jet has a hook for emergencies; its switch is estimated.",
        "master_arm": "The real jet has a master arm switch; place estimated.",
        "fcs_mode": "Not known in the real jet. Switch and place estimated.",
        "lights_exterior": "On the touch screen in the real jet. The knob is on the left console here.",
        "lights_panel": "On the touch screen in the real jet. The knob is on the right console here.",
        "lights_landing": "The real switch is on the left of the panel; place and stops estimated.",
        "hud_brightness": "This jet has no HUD: it is the brightness of the helmet's symbols.",
        "caution_reset": "On the touch screen in the real jet. The button is on the FIRE panel here.",
        "weapon_mode": "On the stick and the touch screen in the real jet. The button is beside the master arm here.",
        "flare": "On the throttle in the real jet. The button is on the WPN BAY panel here.",
        "osb_L_1": "The display has no keys round it. `osb_L_1` to `osb_L_5` and `osb_R_1` to `osb_R_5` are touch "
                   "keys, from left to right in the strip under each half.",
    },
}


def build(jet: str):
    def make(high: bool, atlas_px) -> Cockpit:
        c = Cockpit(high, atlas_px)
        raptor = jet == "f22a"
        f16.glare_shield(c)
        if raptor:
            f16.hud(c, ())
            f16.eyebrows(c)
            raptor_keys(c)
            raptor_panel(c)
        else:
            coaming_middle(c)
            lightning_panel(c)
        tw.left_aux(c, LEFT_AUX[jet])
        right_aux(c, RIGHT_AUX[jet])
        tw.left_console(c, *LEFT_CONSOLE[jet], 2 if raptor else 1)
        right_console(c, RIGHT_CONSOLE[jet])
        s = f16.wall_box(c, -1, 0.262, 50, "CANOPY")
        s.toggle(-3, -5, "@canopy_switch", "OPEN", "CLOSE", label="CANOPY")
        f16.stick(c)
        (tw.throttles if raptor else f16.throttle)(c)
        f16.pedals(c)
        f16.tub(c)
        f16.seat(c)
        if raptor:
            f16.canopy(c)
            c.quad("hud_combiner", TO_BLENDER @ frame((0, 0.5865, -0.034), (1, 0, 0), (0, 0.18, 1)), 194, 188)
        else:
            f16.canopy(c, tw.BOW_F - 0.01)
            tw.windscreen(c, ())
            # The helmet draws the symbols, so this pane only bounds them.
            c.hud_glass = False
            c.quad("hud_combiner", TO_BLENDER @ frame((0, 0.5865, 0.010), (1, 0, 0), (0, 0.18, 1)), 300, 250)
        return c

    return make


if __name__ == "__main__":
    i = sys.argv.index("--jet")
    chosen = sys.argv[i + 1]
    del sys.argv[i:i + 2]
    f16.main(chosen, build(chosen), "cockpit_stealth.py", NOTES[chosen])
