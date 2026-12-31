"""The list of controls a hand can move in a cockpit, and its data file.

Every control is a node `ctl_<id>` of the cockpit model. While the script builds
the panels it notes each one here, and `write` puts the list into
`cockpit_controls.ron`, which the game reads (`sortie-assets`, `cockpit_controls.rs`).
"""

from __future__ import annotations

import math
import re
from pathlib import Path
from typing import Dict, List, NamedTuple, Optional, Sequence, Tuple

# Axes in the frame of a node on a panel: x right, y out of the panel, -z up
# along it. Turning about RIGHT by a negative angle tips a lever up; turning
# about INTO by a positive one is clockwise for the pilot.
RIGHT = (1.0, 0.0, 0.0)
INTO = (0.0, -1.0, 0.0)

# Lean of a bat switch either side of its middle, degrees.
BAT_DEG = 24.0
KNOB_DEG = 270.0

# Stops of the simulated switches, as (name, 1 up, 0 middle or -1 down). The
# first is that of a parked, cold jet, and how the model is exported.
OFF_ON = (("off", -1), ("on", 1))
STOPS = {
    "battery": OFF_ON,
    "generator": OFF_ON,
    "starter": (("off", -1), ("start", 1)),
    "starter_2": (("off", -1), ("start", 1)),
    "parking_brake": (("set", 1), ("off", -1)),
    "hook": (("up", 1), ("down", -1)),
    "canopy_switch": (("close", -1), ("open", 1)),
    "master_arm": (("safe", -1), ("arm", 1)),
    "fcs_mode": (("normal", 1), ("direct", -1)),
    "lights_exterior": OFF_ON,
    "lights_landing": (("off", 0), ("taxi", -1), ("landing", 1)),
}
# Switches that may stand with ON and OFF or without words, and their upper stop.
ONLY_ON = {"oxygen_diluter": "100%", "oxygen_emergency": "emergency"}
SPRING_BACK = {"starter", "starter_2", "jettison_select"}
# Buttons that stay in until they are pressed again.
STAYS_IN = {"nav_update"}

# What the game has a function for. All others move, and nothing else happens;
# each goes in here when its system is built.
SIMULATED = {
    "battery", "generator", "starter", "starter_2", "fuel_cutoff", "fuel_cutoff_2", "parking_brake", "gear_handle",
    "hook", "canopy_switch", "master_arm", "fcs_mode", "lights_exterior", "lights_landing", "lights_panel",
    "hud_brightness", "caution_reset", "weapon_mode", "flare",
    # Electrics and start.
    "generator_2", "bus_tie", "electric_reset", "external_power", "emergency_power_on", "emergency_power_off",
    "emergency_power_test", "emergency_generator", "power_mission_computer", "power_stores", "power_displays",
    "power_up_front", "apu", "engine_master", "engine_master_2",
    # Lights.
    "lights_master", "lights_strobe", "lights_flash", "lights_formation", "lights_tail", "lights_identification",
    "lights_refuel", "lights_nose", "lights_console", "lights_instruments", "lights_data", "lights_displays",
    "lights_keys", "lights_warning", "lights_indexer", "lights_flood", "lights_flood_instruments", "lights_chart",
    "lamp_test",
    # Fuel.
    "fuel_wing_tanks", "fuel_centre_tank", "fuel_transfer", "fuel_dump", "fuel_gauge", "air_refuel",
    # Hydraulics, gear and brakes.
    "brake_channel", "anti_skid", "gear_release", "gear_horn", "launch_bar", "hook_bypass",
    # Air and oxygen.
    "air_source", "air_mode", "air_temperature", "air_flow", "cabin_pressure", "canopy_defog",
    "suit_supply", "suit_test", "oxygen_emergency", "oxygen_diluter", "oxygen_supply",
    "oxygen_generator", "oxygen_master", "oxygen_flow", "oxygen_test",
    # Engines, ice and fire.
    "engine_control", "engine_control_2", "afterburner_reset", "engine_max_power", "engine_fuel",
    "anti_ice_engine", "anti_ice_engine_2", "probe_heat", "windshield_heat", "fire_extinguisher",
    "fire_test", "throttle_friction",
    # Flight controls and autopilot.
    "autopilot_pitch", "autopilot_roll", "ufc_autopilot", "terrain_follow", "terrain_advanced",
    "radar_altimeter", "fly_up", "auto_recover", "trim_pitch", "trim_roll", "trim_yaw",
    "trim_takeoff", "trim_disconnect", "stores_category", "limiter_override", "flaps",
    "flaps_leading_edge", "cas_pitch", "cas_roll", "cas_yaw", "ratio_pitch", "ratio_roll",
    "fcs_reset", "fcs_test", "fcs_power_test", "stick_force", "thrust_vectoring",
    # Screens and HUD.
    "hud_velocity", "hud_attitude", "hud_data", "hud_reticle", "hud_reticle_mode", "hud_airspeed",
    "hud_altitude", "hud_day", "hud_test", "helmet_power", "rwr_brightness", "fuel_flow_brightness",
    "page_radar", "page_map", "page_stores", "page_ground", "page_threats",
    # Navigation, up-front keys and radios.
    "ins_mode", "power_gps", "nav_update", "nav_source", "nav_beacon", "ils_power", "heading_set",
    "course_set", "nav_steerpoint", "attitude_trim", "radio_1_channel", "radio_2_channel",
    "radio_1_volume", "radio_2_volume", "secure_volume", "tower_volume", "chase_volume",
    "intercom_volume", "missile_volume", "rwr_volume", "voice_volume", "warning_volume",
    "tacan_volume", "ils_volume", "voice_warning", "radio_transmit", "radio_relay",
    "radio_antenna", "guard_receiver", "guard_transmit", "secure_mode", "secure_key",
    "secure_fill", "iff_master", "iff_reply", "iff_mode_1", "iff_mode_3", "iff_mode_4",
    "power_datalink", "datalink_mode", "zeroize", "iff_ident", "iff_position", "data_load",
    "key_0", "key_1", "key_2", "key_3", "key_4", "key_5", "key_6", "key_7", "key_8", "key_9",
    "key_clear", "key_enter", "key_menu", "key_recall", "key_shift", "nav_enter", "ufc_nav",
    "ufc_tacan", "ufc_ils", "ufc_beacon", "ufc_datalink", "ufc_com_1", "ufc_com_2", "ufc_iff",
    "ufc_list", "ufc_left_1", "ufc_left_2", "ufc_left_3", "ufc_right_1", "ufc_right_2",
    "ufc_right_3", "ufc_option_1", "ufc_option_2", "ufc_option_3", "ufc_option_4", "ufc_option_5",
    "fault_ack", "ufc_emergency", "ufc_data_control", "ufc_weather",
    # Radar, sensors and defence.
    "radar_power", "radar_transmit", "radar_mode", "radar_range", "radar_elevation", "mode_ground",
    "emission_silent", "emission_level", "rwr_power", "rwr_separate", "rwr_ship", "ew_warning",
    "missile_warning", "dispenser_power", "dispenser_mode", "dispenser_select", "jammer_power",
    "jammer_enable", "jammer_mode", "jammer_set", "jammer_transmit", "jammer_receive",
    "jammer_standby", "sensor_power", "sensor_station_left", "sensor_station_right", "sensor_gain",
    "sensor_level", "laser_arm", "page_cameras", "hud_raster_brightness", "hud_raster_contrast",
    "helmet_camera", "helmet_camera_brightness", "iff_antenna", "intercom_hot_mic",
    "terrain_volume", "master_volume",
    # Stores.
    "bay_main", "bay_side", "jettison_emergency", "jettison_ground", "jettison_select",
    "station_centre", "station_left_inner", "station_left_outer", "station_right_inner",
    "station_right_outer", "weapon_alt_release", "weapon_aux_release",
    # Seat, suit and the test equipment of the XF-15.
    "seat_height", "suit_temperature", "hand_rest", "camera_canard", "camera_nozzle", "camera_tail",
    "camera_rate", "recorder_run", "recorder_event", "recorder_channel", "recorder_rate",
    "telemetry_power", "telemetry_level", "telemetry_channel", "telemetry_strain",
    # Wings of the B-1B.
    "wing_sweep",
}
SIMULATED_SCREENS = ("osb_", "screen_")
ID = re.compile(r"[a-z][a-z0-9]*(_[A-Za-z0-9]+)*")


def simulated(ident: str) -> bool:
    """Whether the game has a function for a control; a cover goes with its switch."""
    ident = ident.removesuffix("_guard")
    return ident in SIMULATED or ident.startswith(SIMULATED_SCREENS)

HEADER = """\
// Every control in the cockpit of this jet that a hand can move. Written by
// tools/blender/{script}; do not edit it, change the script instead.
//
// id           The node of the control is `ctl_<id>` in both cockpit models, with
//              its origin at the real hinge or shaft. Only `gear_handle` is
//              called just that. The same function has the same id in every jet.
// label        The name printed on or beside it, or a plain description.
// kind         Toggle: goes from stop to stop, also a turning one. Guard: cover over
//              the switch that names it. Knob: with two stops it turns freely between
//              them, with more it clicks into each. Button: goes in while pushed.
//              Lever: like Toggle, but a handle to grip.
// axis         Unit vector in the node's own frame. Turn about it by the right-hand
//              rule, or push a Button along it.
// stops        (name, value), in radians, or in metres for a Button. Values count
//              from the pose in the model, which is the first stop (value 0): the
//              position in a parked, cold jet.
//              `gear_handle` alone stands midway in the model.
// spring_back  Returns to the first stop when let go.
// guard        Id of the cover that must be open first.
// radius_m     Size of a comfortable click target round the middle of the node's
//              mesh (handles stand away from their hinge).
// simulated    False: it moves, and nothing else happens.
"""


class Control(NamedTuple):
    id: str
    label: str
    kind: str
    axis: Tuple[float, float, float]
    stops: Sequence[Tuple[str, float]]
    spring_back: bool
    guard: Optional[str]
    radius_m: float
    simulated: bool

    @property
    def node(self) -> str:
        return self.id if self.id == "gear_handle" else f"ctl_{self.id}"


def split_id(name: str) -> Tuple[str, Optional[str]]:
    """Takes `PARK@parking_brake` apart into the printed name and the id."""
    text, _, ident = name.partition("@")
    return text, ident or None


def bat_stops(ident: Optional[str], pos: int, up: str, down: str, own=None):
    """Stops of a bat switch as (name, position); the first is its rest."""
    if own or ident in STOPS:
        return tuple(own or STOPS[ident])
    if ident in ONLY_ON and pos < 0 and (_plain(up) or "on") == "on":
        return (("normal", -1), (ONLY_ON[ident], 1))
    ends = ((_plain(up) or "up", 1), (_plain(down) or "down", -1))
    if pos == 0:
        return (("middle", 0), *ends)
    return ends if pos > 0 else ends[::-1]


def bat_angles(stops, tilt_deg: float = BAT_DEG):
    """(name, radians from the first stop) of stops given as positions."""
    first = stops[0][1]
    return [(name, math.radians(-tilt_deg * (at - first))) for name, at in stops]


def _plain(text: str) -> str:
    return " ".join(text.split()).lower()


class Registry:
    def __init__(self):
        self.all: List[Control] = []

    def add(self, ident: Optional[str], label: str, kind: str, axis, stops, radius_m: float,
            spring_back: bool = False, guard: Optional[str] = None) -> Control:
        """Notes a control. Each needs an id that says what it does and stays the same."""
        if ident is None or not ID.fullmatch(ident):
            raise ValueError(f"control {label!r} needs a lasting id, not {ident!r}")
        if ident.endswith("_guard") != (kind == "Guard"):
            raise ValueError(f"control {ident}: only the cover of a switch ends in _guard")
        if any(c.id == ident for c in self.all):
            raise ValueError(f"control {ident} exists twice")
        c = Control(ident, " ".join(label.split()), kind, axis, list(stops),
                    spring_back or (kind == "Button" and ident not in STAYS_IN) or ident in SPRING_BACK, guard, radius_m, simulated(ident))
        self.all.append(c)
        return c


def _number(v: float) -> str:
    text = f"{v:.4f}".rstrip("0")
    text = "0." if text in ("-0.", "0.") else text
    return text + "0" if text.endswith(".") else text


def write(path: Path, script: str, controls: Sequence[Control], notes: Dict[str, str]) -> None:
    """Writes the data file. `notes` explains single controls by their id."""
    unknown = set(notes) - {c.id for c in controls}
    if unknown:
        raise ValueError(f"notes about controls that do not exist: {sorted(unknown)}")
    # The simulated ones first, in a fixed order.
    ordered = sorted(controls, key=lambda c: (not c.simulated, c.simulated and c.id.startswith("osb_")))
    rows = [HEADER.format(script=script), "(controls: [\n"]
    for c in ordered:
        if c.id in notes:
            rows += [f"    // {line}\n" for line in _wrapped(notes[c.id])]
        stops = ", ".join(f'("{name}", {_number(v)})' for name, v in c.stops)
        guard = f'Some("{c.guard}")' if c.guard else "None"
        axis = ", ".join(_number(v) for v in c.axis)
        label = c.label.replace("\\", "\\\\").replace('"', '\\"')
        rows.append(f'    (id: "{c.id}", label: "{label}", kind: {c.kind}, axis: ({axis}), stops: [{stops}], '
                    f"spring_back: {str(c.spring_back).lower()}, guard: {guard}, radius_m: {_number(c.radius_m)}, "
                    f"simulated: {str(c.simulated).lower()}),\n")
    rows.append("])\n")
    path.write_text("".join(rows), encoding="utf-8")


def _wrapped(text: str, width: int = 100) -> List[str]:
    import textwrap
    return textwrap.wrap(text, width)
