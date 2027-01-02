#!/usr/bin/env python3
"""Builds the Tejas Mk 1 cockpit from the F-16C's kit (headless Blender 5.x).

All geometry, labels and textures are original and made by these scripts.

What is where on the main panel was read off two openly licensed photos of a
display picture (Wikimedia Commons, "Tejas Cockpit image 1" and "Tejas cockpit
image 2", CC BY-SA 4.0), which were only looked at: a light grey panel, a display
with keys at each side, a third between the knees, a keypad with its own small
screen under the HUD, two small standby screens above, amber counters outboard,
captions along the top edge and a centre stick. A test pilot's interview
(hushkit.net, 25 January 2020) also names the three displays, the up-front panel,
the undercarriage panel and a control panel beside the throttle.
ESTIMATED: every size, what the amber counters and the small keys do, and the
side consoles, which the photos hardly show. The tub and seat are the F-16C's;
sill, arches and glass are this jet's own (`tejas_canopy.py`).

Usage:
  blender --background --python tools/blender/cockpit_tejas.py -- \
      --out-dir assets/prepared/tejas --tier both [--preview]
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cockpit_f16c as f16
import cockpit_stealth as st
import cockpit_twins as tw
import tejas_canopy
from cockpit_f16c import TO_BLENDER, Cockpit, Panel, Sub
from cockpit_kit import box, extrude, frame, round_rect
from cockpit_twins import BELOW


class Light(Sub):
    """Control panel in the grey of the main panel, lettered in black."""

    INKS = {f16.WHITE: (22, 24, 26, 255), f16.DIM: (52, 55, 57, 255)}

    def text(self, x, y, s, size=3.6, fill=f16.WHITE, anchor="mm"):
        super().text(x, y, s, size, self.INKS.get(fill, fill), anchor)


def light(p: Panel, x, y, w, h, title) -> Light:
    s = p.sub(x, y, w, h, mat="pale")
    s.__class__, s.title = Light, title.capitalize()
    s.text(0, h / 2 - 5.4, title, 4.0)
    return s


def small_screen(c: Cockpit, p: Panel, x, y, name) -> None:
    """Standby screen of 76 mm in a square black case with a screw in each corner."""
    s = p.sub(x, y, 104, 104, mat="black")
    s.put(extrude(round_rect(100, 100, 5, c.seg(3, 1)), 9, "black", 1.6), 0, 0)
    s.z += 9.0
    tw.screen_lip(c, s, 0, 0, 80, 80)
    c.quad(name, p.at(x, y, s.z + 1.0), 80, 80)


def counters(p: Panel, x, y, rows) -> None:
    """Two counters above each other in a tall black case."""
    s = p.sub(x, y, 58, 158, mat="black")
    for dy, (cell, name) in zip((36, -36), rows):
        s.digits(0, dy, cell, 40, 20)
        s.text(0, dy - 17, name, 4.0)
    for dy in (70, 3, -67):
        s.p.d.line([(s.x - 20, s.y + dy), (s.x + 20, s.y + dy)], f16.DIM, 0.4)


def key(p: Panel, x, y, text, ident, what="") -> None:
    """Black key with white words, straight on the light panel."""
    Sub(p, x, y, 22, 18, -3.2, what or text).button(0, 0, 20, 15, f"{text}@{ident}", "black", 5, size=3.5, what=what)


def main_panel(c: Cockpit) -> None:
    p, fr = f16.panel_base(c)
    v = lambda y: y + BELOW
    # The light face over the kit's dark plate.
    half = [(-350, -144), (-268, -148), (268, -148), (350, -144), (350, 68), (328, 128), (-328, 128), (-350, 68)]
    p.put(extrude(half, 3, "pale", 0.8), 0, 0, 0, density=0.7)

    for side, name in ((-1, "mfd_L"), (1, "mfd_R")):
        f16.mfd(c, p, side * 186, v(-208), name)
    small_screen(c, p, -166, v(-70), "standby_L")
    small_screen(c, p, 166, v(-70), "standby_R")
    counters(p, -301, v(-208), ((52, "FUEL LB"), (51, "FLOW PPH")))
    counters(p, 301, v(-208), ((53, "CHAFF"), (54, "FLARE")))

    # Left shoulder: weapons, and the keys of the autopilot beside them.
    s = light(p, -278, v(-94), 92, 64, "ARMAMENT")
    s.toggle(-27, -8, "@master_arm", "ARM", "SAFE", red=True, label="MASTER ARM")
    s.lamp(20, 12, 60, 26, 12)
    s.button(7, -12, 17, 17, "", "hazard", 7, "JETT@jettison_emergency")
    s.button(31, -12, 17, 14, "WPN@weapon_mode", d=5, size=3.6, what="Weapon select")
    key(p, -240, v(-50), "A/P", "ufc_autopilot", "Autopilot")
    # Right shoulder.
    s = light(p, 278, v(-94), 92, 64, "FIRE / START")
    s.lamp(-27, 10, 1, 26, 13)
    s.toggle(-27, -16, "@fire_extinguisher", "DISCH", "TEST", 0, label="FIRE EXTINGUISHER", spring=True)
    s.toggle(4, -8, "@starter", "START", "OFF", -1, label="ENGINE START")
    s.button(31, -12, 17, 14, "RESET@fcs_reset", d=5, size=3.4, what="Flight control reset")
    key(p, 240, v(-50), "BIT", "fcs_test", "Flight control self-test")

    # The black column of the HUD comes down to the keypad.
    q = Panel(c, fr(-58, 16), 206, 112)
    q.put(extrude(round_rect(206, 112, 5, c.seg(3, 1)), 60, "black", 2.0), 0, 0, -60, density=0.6)
    s = Sub(q, 0, 0, 200, 108, -3.2, "HUD")
    s.knob(-80, -20, 7, 12, "BRT@hud_brightness", label="HUD BRT")
    s.knob(80, -20, 7, 12, "CONT@hud_raster_contrast", label="HUD CONT")
    s.toggle(-50, -20, "HUD@hud_day", "DAY", "NIGHT", 1, label="HUD DAY / NIGHT")
    s.button(50, -20, 15, 13, "TEST@hud_test", d=5, size=3.6, what="HUD TEST")
    s.put(box(70, 26, 10, "steel", 2.0), 0, -22, density=0.6)

    keypad(c, fr)


def keypad(c: Cockpit, fr) -> None:
    """Up-front panel, and below it the third display between the knees."""
    p = Panel(c, fr(-262, 20), 206, 296)
    p.put(extrude(round_rect(206, 296, 6, c.seg(3, 1)), 190, "pale", 2.0), 0, 0, -190, density=0.6)
    s = p.sub(0, 90, 198, 108, mat="black", screws=False)
    s.title = "Up-front panel"
    for i, lab in enumerate(("1", "2\nN", "3", "4\nW", "5", "6\nE", "7", "8\nS", "9", "CLR", "0", "ENT")):
        ident = {"CLR": "clear", "ENT": "enter"}.get(lab, lab[0])
        s.button(-84 + 19 * (i % 3), 42 - 16 * (i // 3), 17, 13.5, f"{lab}@key_{ident}", d=6, size=4.0)
    tw.screen_lip(c, s, 20, 20, 92, 60)
    s.put(box(92, 60, 0.8, "face", 0.0), 20, 20, density=0.5)
    c.quad("ded", p.at(s.x + 20, s.y + 20, s.z + 1.4), 92, 41)
    for i, (lab, ident) in enumerate((("COM1", "ufc_com_1"), ("COM2", "ufc_com_2"), ("LIST", "ufc_list"), ("RCL", "key_recall"))):
        s.button(86, 42 - 16 * i, 17, 13.5, f"{lab}@{ident}", d=6, size=3.6)
    for i, (lab, ident) in enumerate((("A/G", "mode_ground"), ("NAV", "ufc_nav"), ("TCN", "ufc_tacan"), ("ILS", "ufc_ils"), ("IFF", "ufc_iff"), ("D/L", "ufc_datalink"), ("PAGE", "key_menu"), ("BCN", "ufc_beacon"))):
        s.button(-82 + 23.4 * i, -38, 21, 12, f"{lab}@{ident}", d=5, size=3.8)
    # The third display has its own pages; it begins with the compass.
    f16.mfd(c, p, 0, -52, None)
    c.quad("mfd_C", p.at(0, -52, 7.8), 110, 110)


LEFT_AUX = (("GEAR / BRAKES", (("T", "LIGHTS@lights_landing", "LDG", "TAXI", 0), ("T", "ANTI-SKID@anti_skid", 1), ("T", "PARK@parking_brake", -1), ("B", "HORN SIL@gear_horn"))),
            ("STORES", (("B", "SEL JETT@jettison_select"), ("T", "PROBE@air_refuel", "EXT", "RET", -1), ("T", "CANOPY@canopy_switch", "OPEN", "CLOSE", 0))))
RIGHT_AUX = (("ENGINE", (("T", "FUEL@engine_fuel", 1), ("T", "JFS@apu", "RUN", "OFF", -1), ("T", "FADEC@engine_control", 1))),
             ("POWER", (("T", "BATT@battery", 1), ("T", "GEN@generator", 1), ("T", "EMER GEN@emergency_generator", "AUTO", "MAN", 1))))
LEFT_CONSOLE = (
    (("FLIGHT CONTROL", (("K", "YAW TRIM@trim_yaw", "centre"), ("B", "T/O TRIM@trim_takeoff")), (("G", "DFCC@fcs_mode", "black"), ("T", "A/P@autopilot_pitch", "ALT HOLD", "ATT HOLD", 0))),
     ("FUEL", (("T", "WINGS@fuel_wing_tanks", "NORM", "STOP", 1), ("T", "CTR@fuel_centre_tank", "NORM", "STOP", 1)), (("K", "GAUGE@fuel_gauge", ("INT", "", "EXT")), ("T", "XFER@fuel_transfer", "AUTO", "STOP", 1))),
     ("MISC", (("T", "SEAT ADJ@seat_height", "UP", "DN", 0), ("T", "SUIT@suit_supply", 1)), (("T", "NOSE LT@lights_nose", 0), ("B", "LAMP@lamp_test")))),
    (("RADAR", (("K", "POWER@radar_power"), ("K", "RANGE@radar_range"), ("K", "ELEV@radar_elevation"), ("K", "MODE@radar_mode"))),
     ("EXTERIOR LIGHTS", (("K", "POSITION@lights_exterior"), ("K", "FORMATION@lights_formation"), ("T", "ANTI-COLL@lights_strobe", 1), ("T", "REFUEL@lights_refuel", -1))),
     ("VOLUME", (("K", "RADIO 1@radio_1_volume"), ("K", "RADIO 2@radio_2_volume"), ("K", "MSL@missile_volume"), ("K", "RWR@rwr_volume"), ("K", "TCN@tacan_volume"))),
     ("IFF", (("K", "MASTER@iff_master"), ("T", "MODE 1@iff_mode_1", 1), ("T", "MODE 3@iff_mode_3", 1), ("T", "MODE 4@iff_mode_4", 0), ("K", "REPLY@iff_reply")))),
)
RIGHT_CONSOLE = (
    ("COUNTERMEASURES", (("K", "DISPENSER@dispenser_mode"), ("T", "RWR@rwr_power", 1), ("B", "FLARE@flare", "yellow"))),
    ("NAVIGATION", (("K", "INS@ins_mode"), ("K", "WAYPOINT@nav_steerpoint"), ("K", "SOURCE@nav_source", ("NAV", "", "TCN", "", "ILS")), ("B", "ENTER@nav_enter"))),
    ("AIR CONDITION", (("K", "TEMP@air_temperature"), ("K", "FLOW@air_flow"), ("K", "MODE@air_mode"), ("T", "PRESS@cabin_pressure", "NORM", "DUMP", 1))),
    ("INTERIOR LIGHTS", (("K", "CONSOLE@lights_panel"), ("K", "DISPLAY@lights_displays"), ("K", "FLOOD@lights_flood"), ("K", "WARN@lights_warning"), ("K", "CHART@lights_chart"))),
    ("ANTI-ICE", (("T", "PITOT@probe_heat", 1), ("T", "ENGINE@anti_ice_engine", 0), ("T", "WINDSHLD@windshield_heat", -1))),
    ("SECURE VOICE", (("K", "MODE@secure_mode"), ("K", "VOLUME@secure_volume"), ("G", "ZEROIZE@zeroize"))),
)
NOTES = {
    "battery": "Place estimated, like every switch of this jet without a note.",
    "starter": "How the real jet is started from the cockpit is not published. Switch and place estimated.",
    "fuel_cutoff": "Nothing is published about the shut-off stop of the throttle. Latch and place estimated.",
    "fcs_mode": "Not known in the real jet. DFCC is its digital flight control computer.",
    "canopy_switch": "The real hood swings open to the side; how it is worked is estimated.",
    "caution_reset": "The MASTER CAUTION lamp is the button.",
    "hud_brightness": "On the HUD's own column. Place estimated.",
    "weapon_mode": "In the real jet on the stick or throttle. Place estimated.",
    "flare": "In the real jet on the stick or throttle. Place estimated.",
}


def build(high: bool, atlas_px) -> Cockpit:
    c = Cockpit(high, atlas_px)
    tejas_canopy.fit()
    f16.glare_shield(c)
    f16.hud(c, ())
    f16.eyebrows(c)
    main_panel(c)
    tw.left_aux(c, LEFT_AUX)
    st.right_aux(c, RIGHT_AUX)
    tw.left_console(c, *LEFT_CONSOLE, engines=1)
    tw.right_console(c, RIGHT_CONSOLE)
    f16.stick(c, (0.0, 0.405, -0.870), 0.235)
    f16.throttle(c)
    f16.pedals(c, "pale")
    f16.tub(c)
    f16.seat(c)
    tejas_canopy.bulkhead(c)
    tejas_canopy.windscreen(c)
    tejas_canopy.hood(c)
    c.quad("hud_combiner", TO_BLENDER @ frame((0, 0.5865, -0.034), (1, 0, 0), (0, 0.18, 1)), 194, 188)
    return c


if __name__ == "__main__":
    f16.main("tejas", build, "cockpit_tejas.py", NOTES)
