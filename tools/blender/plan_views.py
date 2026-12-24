"""Draws every jet in every paint from straight above, all at one scale, for the website's drawing sheet.

Usage: blender -b --factory-startup -P tools/blender/plan_views.py -- [JET ...]    (default: all)

Writes website/media/plan/<jet>_<livery>.webp without a background. Every
picture is WIDTH_M by HEIGHT_M of real size, nose up and centred, so pictures
shown at equal widths are to scale. docs/website-plan.md says how they are used.
"""

import math
import re
import sys
from pathlib import Path

import bpy
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "website/media/plan"
JETS = ("f16c", "fa18c", "f35a", "f15c", "f22a", "xf15")
WIDTH_M, HEIGHT_M = 14.4, 20.8
PX_PER_M = 60


def liveries(jet):
    """The paint inside the model, then those with a picture of their own."""
    text = (ROOT / f"data/aircraft/{jet}/liveries.ron").read_text(encoding="utf-8")
    return re.findall(r'\(id: "(\w+)"', text)


def set_up(jet):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(ROOT / f"data/aircraft/{jet}/{jet}_high_lod0.glb"))
    points = []
    for o in bpy.data.objects:
        if o.type != "MESH":
            continue
        # Flames are drawn by the game only while the burner is lit.
        o.hide_render = "plume" in o.name
        if not o.hide_render:
            points += [o.matrix_world @ Vector(c) for c in o.bound_box]
    ys = [p.y for p in points]
    scene = bpy.context.scene
    camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = HEIGHT_M  # the longer side
    camera.location = (0, (min(ys) + max(ys)) / 2, 40)
    camera.rotation_euler = (0, 0, math.pi)  # the models look along -Y
    scene.collection.objects.link(camera)
    scene.camera = camera
    sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
    sun.data.energy, sun.data.angle = 3.6, math.radians(4)
    sun.rotation_euler = (math.radians(38), math.radians(32), 0)
    scene.collection.objects.link(sun)
    world = bpy.data.worlds.new("world")
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs[0].default_value = (0.86, 0.93, 1.0, 1)
    world.node_tree.nodes["Background"].inputs[1].default_value = 0.75
    scene.world = world
    r = scene.render
    r.engine = "BLENDER_EEVEE"  # flat light from above looks the same in Cycles and takes six times as long there
    r.film_transparent = True
    r.resolution_x, r.resolution_y = round(WIDTH_M * PX_PER_M), round(HEIGHT_M * PX_PER_M)
    scene.view_settings.view_transform = "Standard"
    r.image_settings.file_format = "WEBP"
    r.image_settings.color_mode = "RGBA"
    r.image_settings.quality = 84
    print(f"{jet}: {max(ys) - min(ys):.2f} m long")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for jet in sys.argv[sys.argv.index("--") + 1:] or JETS if "--" in sys.argv else JETS:
        set_up(jet)
        for livery in liveries(jet):
            if livery != "standard":
                paint = bpy.data.images.load(str(ROOT / f"data/aircraft/{jet}/liveries/{livery}_high.png"))
                for material in bpy.data.materials:
                    for node in material.node_tree.nodes if material.node_tree else ():
                        if node.type == "TEX_IMAGE" and node.image and node.image.name.startswith("albedo"):
                            node.image = paint
                            paint.name = "albedo"
            bpy.context.scene.render.filepath = str(OUT / f"{jet}_{livery}.webp")
            bpy.ops.render.render(write_still=True)


main()
