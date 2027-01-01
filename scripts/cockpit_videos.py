#!/usr/bin/env python3
"""Records two videos from the cockpit of the XF-15: a tour of its switches, and a cold start.

Both, 1920x1080 at 60 pictures a second, from nothing:

       python3 scripts/cockpit_videos.py

One of them, or a small quick draft to look at:

       python3 scripts/cockpit_videos.py tour
       python3 scripts/cockpit_videos.py coldstart --draft

Needs cargo and ffmpeg. The videos go to .scratch/cockpit/ (or --out), and each clip of them alone to clips/ there.
The game draws picture by picture, so a slow computer only takes longer: its speed does not show in the video.
It flies each take (crates/sortie-app/src/tour.rs): a camera on rails, and a hand that really works the switches.
The cold start shows the game's own ring and name on each switch, as under the mouse pointer. Nothing else is drawn on
the pictures; they are only made a little brighter.
"""

import argparse
import os
import random
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
KINDS = dict(re.findall(r'id:\s*"([^"]+)".*?kind:\s*(\w+)', (ROOT / "data/aircraft/xf15/cockpit_controls.ron").read_text(encoding="utf-8"), re.S))
"""How each control moves: Toggle, Guard, Knob, Button or Lever."""
BRIGHTER = "eq=gamma=1.3:saturation=1.05"
"""The cockpit is dim beside the sky, so its dark parts come up."""

# Places are metres to the left of the pilot's eye, up and ahead: camera, the point it looks at, height of the picture.
WIDE = ((0, 0, -0.05), (0, -0.25, 0.6), 64)
NEARER = ((0, -0.03, 0.04), (0, -0.27, 0.6), 58)
UPFRONT = ((0, -0.12, 0.16), (0, -0.215, 0.5), 40)
SCREENS = ((0.17, -0.27, 0.19), (0.172, -0.365, 0.57), 40)
ATTITUDE = ((0, -0.36, 0.22), (0, -0.545, 0.51), 46)
GAUGES = ((-0.15, -0.28, 0.18), (-0.165, -0.38, 0.56), 52)
TEST = ((0.27, -0.31, 0.28), (0.285, -0.42, 0.56), 36)
GEAR = ((0.33, -0.28, 0.28), (0.33, -0.51, 0.47), 44)
THROTTLES = ((0.3, -0.2, 0.12), (0.3, -0.545, 0.31), 46)
OUTSIDE = ((0.31, -0.2, -0.06), (0.31, -0.545, 0.09), 46)
INTERCOM = ((0.33, -0.3, -0.2), (0.33, -0.545, -0.16), 72)
ENGINES = ((-0.285, -0.27, 0.2), (-0.285, -0.545, 0.355), 33)
AIR = ((-0.325, -0.22, 0.04), (-0.325, -0.545, 0.2), 38)
LIGHTS = ((-0.325, -0.2, -0.17), (-0.325, -0.545, -0.01), 46)
OXYGEN = ((-0.345, -0.24, -0.35), (-0.345, -0.545, -0.2), 40)
CANOPY = ((-0.3, -0.25, 0.08), (-0.41, -0.43, 0.29), 46)


class Take:
    """One flight without a cut. `views` are (second, place): the camera stands still or glides between them. The
    seconds are those of the flight; what is before `start` is flown but not drawn."""

    def __init__(self, name, args, start, end, views, touches=(), reel=None, names=False):
        self.name, self.args, self.start, self.end = name, args, start, end
        self.views, self.touches, self.reel, self.names = views, list(touches), reel, names


def work(at, control):
    """Moves a control and puts it back, so that the jet stays as it was."""
    kind = KINDS[control]
    if control in STILL:
        return []
    if kind == "Button" or control.startswith("screen_") or control == "fire_extinguisher":
        return [(at, control, "Hold(0.28)")]
    if kind == "Knob":
        # Three steps back and three on, which ends where it began wherever that was.
        return [(at + 0.07 * k, control, "Back" if k < 3 else "Next") for k in range(6)]
    return [(at, control, "Next"), (at + 0.42, control, "Back")]


# Not moved: the engines would stop, or the jet would sit down.
STILL = {"gear_handle", "fuel_cutoff", "fuel_cutoff_2", "starter", "starter_2", "engine_master", "engine_master_2"}


def toured(name, args, start, stops):
    """A take that goes from panel to panel. A stop is (place, seconds, controls, own touches); controls that are in
    one string with spaces between are worked in quick succession."""
    # The brake holds the jet, which would creep forward with its engines at idle.
    at, views, touches = start, [], [(0.3, "parking_brake", "Next")]
    # No hand keeps time like a clock, but it is the same hand in every recording.
    hand = random.Random(name)
    for place, length, rows, own in stops:
        # It glides for 1.1 s of each stop, half before and half after the change.
        views += [(at + (0.55 if views else 0), place), (at + length - 0.55, place)]
        first, gap = at + 0.75, (length - 1.55) / max(len(rows), 1)
        touches += [(first + t, c, what) for t, c, what in own]
        for i, ids in enumerate([] if own else rows):
            ids = ids.split()
            for k, control in enumerate(ids):
                late = hand.uniform(0, 0.3) * gap / len(ids)
                touches += work(first + (i + 0.8 * k / len(ids)) * gap + late, control)
        at += length
    return Take(name, args, start, at, views, touches)


RUNWAY = "--runway --sky noon"
TOUR = [
    toured("front", f"{RUNWAY} --sun 160,40", 3.0, [
        (WIDE, 3.6, [], []),
        (UPFRONT, 6.4, [
            "caution_reset", "fault_ack", "iff_ident",
            "ufc_left_1 ufc_left_2 ufc_left_3", "ufc_right_1 ufc_right_2 ufc_right_3",
            "key_1 key_2 key_3 key_4 key_5 key_6 key_7 key_8 key_9 key_0",
            "key_shift key_menu iff_position key_clear", "radio_1_volume radio_2_volume",
        ], []),
        (SCREENS, 7.4, [
            "osb_L_5", "osb_L_14", "osb_L_12",
            "osb_L_13", "osb_L_20",
            "screen_R_gain screen_R_symbols", "screen_R_brightness screen_R_contrast",
        ], []),
        (ATTITUDE, 4.4, [
            "attitude_trim", "nav_source", "fuel_gauge",
            "heading_set", "course_set",
        ], []),
        (GAUGES, 3.6, ["caution_reset"],
         [(0.2, "caution_reset", "Hold(2.0)")]),
        (TEST, 4.6, [
            "fire_extinguisher", "recorder_run", "recorder_event",
            "hud_brightness", "recorder_channel", "recorder_rate",
        ], []),
        (GEAR, 5.2, [
            "hook", "lights_landing", "anti_skid", "parking_brake",
            "gear_handle", "trim_takeoff", "ratio_roll", "ratio_pitch",
        ], []),
    ]),
    toured("left", f"{RUNWAY} --sun 160,65", 3.0, [
        (THROTTLES, 7.0, [
            "fuel_cutoff", "fuel_cutoff_2", "throttle_friction",
            "cas_yaw", "cas_roll", "cas_pitch", "fcs_test",
            "fcs_mode_guard fcs_mode", "fuel_wing_tanks", "fuel_centre_tank",
            "fuel_dump", "air_refuel",
        ], [(i * 0.454, c, t) for i, c, t in [
            (2, "throttle_friction", "Back"), (2.5, "throttle_friction", "Next"), (3, "cas_yaw", "Next"), (3.9, "cas_yaw", "Back"),
            (4, "cas_roll", "Next"), (4.9, "cas_roll", "Back"), (5, "cas_pitch", "Next"), (5.9, "cas_pitch", "Back"), (6, "fcs_test", "Hold(0.28)"),
            (6.7, "fcs_mode_guard", "Next"), (7.3, "fcs_mode", "Next"), (8.1, "fcs_mode", "Back"), (8.5, "fcs_mode_guard", "Back"),
            (8, "fuel_wing_tanks", "Next"), (8.9, "fuel_wing_tanks", "Back"), (9, "fuel_centre_tank", "Next"), (9.9, "fuel_centre_tank", "Back"),
            (10, "fuel_dump", "Next"), (10.9, "fuel_dump", "Back"), (11, "air_refuel", "Next"), (11.9, "air_refuel", "Back")]]),
        (OUTSIDE, 6.4, [
            "seat_height", "fly_up", "lights_nose", "lamp_test",
            "lights_exterior", "lights_formation", "lights_strobe", "lights_tail",
            "telemetry_power", "telemetry_level", "telemetry_channel", "telemetry_strain",
        ], []),
        (INTERCOM, 5.2, [
            "tower_volume", "chase_volume", "warning_volume", "ils_volume",
            "tacan_volume", "iff_master", "iff_mode_1", "iff_mode_3",
            "iff_reply", "suit_test",
        ], []),
    ]),
    toured("right", f"{RUNWAY} --sun 190,62", 3.0, [
        (ENGINES, 6.8, [
            "battery", "apu", "starter", "starter_2",
            "generator", "generator_2", "engine_master_guard",
            "engine_master_2_guard", "engine_control", "engine_control_2",
            "emergency_generator", "external_power",
        ], []),
        (AIR, 4.8, [
            "ins_mode", "nav_update", "nav_steerpoint", "nav_enter",
            "air_temperature", "air_flow", "air_source", "air_mode",
        ], []),
        (LIGHTS, 6.6, [
            "lights_panel", "lights_instruments", "lights_flood", "lights_warning",
            "lights_chart", "probe_heat", "anti_ice_engine", "anti_ice_engine_2",
            "windshield_heat", "camera_nozzle", "camera_canard", "camera_tail",
            "camera_rate",
        ], []),
        (OXYGEN, 2.9, [
            "oxygen_emergency", "oxygen_diluter", "oxygen_supply"], []),
        (CANOPY, 2.6, ["canopy_switch"], []),
    ]),
    Take("flight", "--start-at 0.85,2500 --sky noon --sun 150,38", 2.0, 11.0,
         [(2.0, SCREENS), (5.2, SCREENS), (6.8, WIDE), (11.0, WIDE)],
         reel="flight: [(at: 0.0, throttle: 0.8), (at: 2.4, throttle: 0.9), (at: 3.0, bank: 55.0, climb: 4.0, pull: 0.5, throttle: 1.0), "
              "(at: 4.6, bank: -50.0, climb: 6.0, pull: 0.6, throttle: 1.0), (at: 6.4, bank: 30.0, climb: 8.0, pull: 0.2, throttle: 1.0), "
              "(at: 8.0, climb: 10.0, throttle: 1.0), (at: 20.0, climb: 10.0, throttle: 1.0)]"),
]

# The whole start is one flight. Every take flies it again from the beginning and draws its own part.
STEPS = [
    (7.0, "battery"), (10.0, "apu"), (32.0, "starter_2"),
    (41.0, "fuel_cutoff_2"), (56.0, "generator_2"), (66.0, "starter"), (75.0, "fuel_cutoff"),
    (100.0, "generator"), (103.2, "lights_exterior"), (106.6, "canopy_switch"),
    (112.6, "lights_landing"), (114.2, "parking_brake"),
]
# The helper of the game would switch the jet fuel starter on by itself, but it leaves alone what a hand has touched.
HANDS = [(0.2, "apu", "Next"), (0.5, "apu", "Back")] + [(t, c, "Next") for t, c in STEPS]


def started(name, sun, start, end, views):
    return Take(name, f"--parked --sky noon --sun {sun}", start, end, views, HANDS, names=True)


COLD = [
    started("dark", "70,62", 1.0, 12.6, [(1.0, WIDE), (4.2, NEARER), (6.0, ENGINES), (12.6, ENGINES)]),
    started("crank", "70,42", 30.8, 49.5, [(30.8, ENGINES), (33.0, ENGINES), (34.4, GAUGES), (38.4, GAUGES), (40.0, THROTTLES), (41.9, THROTTLES),
                                 (43.4, GAUGES), (49.5, GAUGES)]),
    started("wakes", "70,62", 54.4, 64.4, [(54.4, ENGINES), (56.9, ENGINES), (58.6, NEARER), (60.0, NEARER), (64.4, UPFRONT)]),
    started("second", "70,62", 65.0, 68.4, [(65.0, ENGINES), (68.4, ENGINES)]),
    started("fuel", "70,42", 74.0, 81.5, [(74.0, THROTTLES), (76.0, THROTTLES), (77.6, SCREENS), (81.5, SCREENS)]),
    started("ready", "70,62", 99.0, 121.0, [(99.0, ENGINES), (100.8, ENGINES), (102.4, OUTSIDE), (104.0, OUTSIDE), (105.8, CANOPY), (107.2, CANOPY),
                                  (108.6, WIDE), (110.6, WIDE), (112.0, GEAR), (115.0, GEAR), (116.6, WIDE), (121.0, NEARER)]),
]
VIDEOS = {"tour": ("xf15_cockpit_tour", TOUR), "coldstart": ("xf15_cold_start", COLD)}


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *map(str, args)], check=True)


def tour_file(take):
    keys = [f"(at: {t:.3f}, eye: {tuple(map(float, e))}, aim: {tuple(map(float, a))}, fov: {float(f)})" for t, (e, a, f) in take.views]
    touches = [f'({t:.3f}, "{c}", {what})' for t, c, what in take.touches]
    return f"Tour(keys: [{', '.join(keys)}], touches: [{', '.join(touches)}], names: {str(take.names).lower()})"


def whole(picture):
    """Whether the game has finished writing a PNG file."""
    try:
        with picture.open("rb") as f:
            f.seek(-12, os.SEEK_END)
            return f.read()[4:8] == b"IEND"
    except OSError:
        return False


def record(game, take, folder, size, fps, tier):
    """Flies a take. Its pictures go into a video while it runs, for alone they would fill the disk."""
    shutil.rmtree(folder, ignore_errors=True)
    # A config folder of its own: the player's settings must not show.
    config = folder / "config/sortie"
    config.mkdir(parents=True)
    (config / "settings.ron").write_text("(flight_hints: false, radio_calls: false, taxi_line: false, hud_style: Minimal, "
                                         "pilot: (mouse_steering: Off, wind: Calm, show_body: false))")
    (folder / "tour.ron").write_text(tour_file(take))
    args = take.args.split()
    if take.reel:
        mount = "On((eye: (5.7, 0.0, 1.0), aim: (9.0, 0.0, 1.0), fov: 60.0))"
        (folder / "reel.ron").write_text(f"Reel(shots: [(at: 0.0, camera: {mount})], {take.reel})")
        args += ["--reel", str(folder / "reel.ron")]
    env = os.environ | {"SORTIE_DATA": str(ROOT / "data"), "SDL_AUDIODRIVER": "dummy", "APPDATA": str(folder / "config"),
                        "XDG_CONFIG_HOME": str(folder / "config"), "XDG_DATA_HOME": str(folder / "data")}
    if sys.platform.startswith("linux"):
        # Without a window. Elsewhere one shows, which must stay as it is.
        env.setdefault("SDL_VIDEODRIVER", "offscreen")
    count = round((take.end - take.start) * fps)
    command = [game, "--aircraft", "xf15", "--camera", "cockpit", *args, "--tour", folder / "tour.ron", "--plain", "--no-vsync", "--no-packs",
               "--tier", tier, "--render-scale", "1", "--cinema", "off", "--motion-blur", "off", "--size", "{}x{}".format(*size),
               "--frames", count, "--record", folder, "--record-fps", fps, "--record-from", f"{take.start:.4f}"]
    with (folder / "game.log").open("w") as log:
        flying = subprocess.Popen(list(map(str, command)), cwd=ROOT, env=env, stdout=log, stderr=log)
        film = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "image2pipe", "-c:v", "png", "-framerate", str(fps), "-i", "-", "-c:v", "libx264",
                                 "-crf", "8", "-preset", "veryfast", "-pix_fmt", "yuv444p", str(folder / "pictures.mp4")], stdin=subprocess.PIPE)
        try:
            for n in range(1, count + 1):
                picture = folder / f"{n:05d}.png"
                while not whole(picture):
                    if flying.poll() is not None and not whole(picture):
                        sys.exit(f"the game stopped at picture {n} of {count}: see {folder / 'game.log'}")
                    time.sleep(0.01)
                film.stdin.write(picture.read_bytes())
                picture.unlink()
                if n % fps == 0 or n == count:
                    print(f"\r  {take.name}: {n}/{count} pictures", end="", flush=True)
            film.stdin.close()
            if film.wait() or flying.wait():
                sys.exit(f"\n{take.name} was not recorded: see {folder / 'game.log'}")
        finally:
            for p in (flying, film):
                if p.poll() is None:
                    p.kill()
    print()
    if "unknown control" in (folder / "game.log").read_text(encoding="utf-8", errors="replace"):
        sys.exit(f"{take.name} names a control that the jet lacks: see {folder / 'game.log'}")


def clip(take, folder, fps, out):
    """Pictures and sound of a take in one file."""
    length = round((take.end - take.start) * fps) / fps
    # A very short fade, so that the sound does not click at a cut.
    sound = f"apad,atrim=0:{length:.5f},loudnorm=I=-20:TP=-2,aresample=48000,afade=t=in:d=0.05,afade=t=out:st={length - 0.05:.3f}:d=0.05"
    colours = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]
    ffmpeg("-i", folder / "pictures.mp4", "-i", folder / "sound.wav", "-vf", f"{BRIGHTER},scale=out_color_matrix=bt709,format=yuv420p", "-af", sound,
           "-c:v", "libx264", "-crf", 16, "-preset", "slow", *colours, "-c:a", "aac", "-b:a", "192k", "-t", f"{length:.5f}", "-movflags", "+faststart", out)


def join(clips, out):
    """One film of all clips, with plain cuts."""
    inputs = [a for c in clips for a in ("-i", c)]
    parts = "".join(f"[{i}:v][{i}:a]" for i in range(len(clips)))
    ffmpeg(*inputs, "-filter_complex", f"{parts}concat=n={len(clips)}:v=1:a=1[v][a]", "-map", "[v]", "-map", "[a]", "-c:v", "libx264", "-crf", 17,
           "-preset", "slow", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", out)


def main():
    ask = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ask.add_argument("videos", nargs="*", help=f"{' or '.join(VIDEOS)}; both without it")
    ask.add_argument("--draft", action="store_true", help="640x360 with 10 pictures a second, to look at")
    ask.add_argument("--takes", nargs="*", help="record only these again; the others must be there from before")
    ask.add_argument("--tier", default="high", choices=["potato", "medium", "high"])
    ask.add_argument("--game", type=Path, help="a game that is built already")
    ask.add_argument("--out", type=Path, default=ROOT / ".scratch/cockpit")
    o = ask.parse_args()
    if unknown := set(o.videos) - set(VIDEOS):
        ask.error(f"no such video: {', '.join(unknown)}")
    for tool in ["ffmpeg"] + ([] if o.game else ["cargo"]):
        if not shutil.which(tool):
            sys.exit(f"{tool} is not installed, or not on the PATH")
    size, fps = ((640, 360), 10) if o.draft else ((1920, 1080), 60)
    game = o.game
    if not game:
        subprocess.run(["cargo", "build", "--release", "-p", "sortie-app"], cwd=ROOT, check=True)
        target = Path(os.environ.get("CARGO_TARGET_DIR", "target"))
        game = ROOT / target / "release" / ("sortie.exe" if os.name == "nt" else "sortie")
    out = o.out.resolve()
    for video in o.videos or VIDEOS:
        name, takes = VIDEOS[video]
        print(f"{name}: {sum(t.end - t.start for t in takes):.0f} seconds")
        draft = "_draft" if o.draft else ""
        (out / "clips").mkdir(parents=True, exist_ok=True)
        clips = [out / "clips" / f"{name}_{n}_{t.name}{draft}.mp4" for n, t in enumerate(takes, 1)]
        for take, file in zip(takes, clips):
            if o.takes is None or take.name in o.takes:
                folder = out / "takes" / f"{video}_{take.name}{draft}"
                record(game.resolve(), take, folder, size, fps, o.tier)
                clip(take, folder, fps, file)
                shutil.rmtree(folder)
        film = out / f"{name}{draft}.mp4"
        join(clips, film)
        print(f"  {film}")


if __name__ == "__main__":
    main()
