#!/usr/bin/env python3
"""Headless Blender 5.x 4-view turntable contact-sheet renderer for Sortie aircraft
visual inspection (docs/aircraft-gallery/).

Usage:
  blender --background --python tools/blender/render_turntable.py -- \
    --input assets/prepared/f16c/f16c_high_lod0.glb \
    --out docs/aircraft-gallery/f16c_lod0.png \
    [--size 1280x720]
"""

from __future__ import annotations

import argparse
import math
import sys
from pathlib import Path

import bpy
from mathutils import Vector
from PIL import Image, ImageDraw


def parse_args() -> argparse.Namespace:
    argv = sys.argv
    argv = argv[argv.index("--") + 1 :] if "--" in argv else []
    p = argparse.ArgumentParser()
    p.add_argument("--input", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--size", default="1280x720")
    p.add_argument("--label", default="")
    p.add_argument("--mode", choices=["external", "cockpit"], default="external")
    return p.parse_args(argv)


def look_at(cam_obj: bpy.types.Object, target: Vector) -> None:
    direction = target - cam_obj.location
    rot_quat = direction.to_track_quat("-Z", "Y")
    cam_obj.rotation_euler = rot_quat.to_euler()


def main() -> None:
    args = parse_args()
    w_str, h_str = args.size.lower().split("x")
    full_w, full_h = int(w_str), int(h_str)
    panel_w, panel_h = full_w // 2, full_h // 2

    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(Path(args.input).resolve()))

    mesh_objs = [o for o in bpy.data.objects if o.type == "MESH"]
    verts = []
    for o in mesh_objs:
        mat = o.matrix_world
        verts.extend(mat @ v.co for v in o.data.vertices)
    if not verts:
        raise RuntimeError(f"No mesh vertices in {args.input}")

    bmin = Vector((min(v.x for v in verts), min(v.y for v in verts), min(v.z for v in verts)))
    bmax = Vector((max(v.x for v in verts), max(v.y for v in verts), max(v.z for v in verts)))
    center = 0.5 * (bmin + bmax)
    radius = max((bmax - bmin).length * 0.5, 1.0)
    total_tris = sum(len(o.data.polygons) for o in mesh_objs)

    scene = bpy.context.scene
    # Use Workbench (fast, clean, software-CPU friendly with textures + studio specular lighting)
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.display.shading.light = "STUDIO"
    scene.display.shading.color_type = "TEXTURE"
    scene.display.shading.show_specular_highlight = True
    scene.display.shading.show_cavity = True
    scene.display.shading.cavity_ridge_factor = 0.45
    scene.display.shading.cavity_valley_factor = 0.55

    # Clean sky-blue horizon backdrop (docs/art-bible.md cool aviation daylight)
    world = bpy.data.worlds.new("SortieStudio")
    scene.world = world
    world.color = (0.34, 0.48, 0.66)

    scene.render.resolution_x = panel_w
    scene.render.resolution_y = panel_h
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"

    cam_data = bpy.data.cameras.new("Cam")
    cam_data.lens = 45.0
    cam_data.clip_start = 0.1
    cam_data.clip_end = 500.0
    cam = bpy.data.objects.new("Cam", cam_data)
    scene.collection.objects.link(cam)
    scene.camera = cam

    dist = radius * 2.55
    if args.mode == "cockpit":
        eye_obj = bpy.data.objects.get("eye_point_cockpit")
        eye = eye_obj.matrix_world.translation.copy() if eye_obj else (center + Vector((0.0, 0.22, 0.24)))
        cam_data.lens = 24.0
        views = [
            ("PILOT EYE POV (HUD)", eye, eye + Vector((0.0, -1.0, -0.06)), "Y"),
            ("INSTRUMENTS / MFDs", eye + Vector((0.0, 0.04, 0.05)), eye + Vector((0.0, -0.8, -0.42)), "Y"),
            ("3/4 COCKPIT CUTAWAY", center + Vector((0.85, 0.75, 0.72)), center, "Y"),
            ("HOTAS / SIDE CONSOLES", center + Vector((-0.78, 0.65, 0.62)), center + Vector((0.0, -0.1, -0.1)), "Y"),
        ]
    else:
        # In Blender Z-up space: nose is -Y, port is +X, up is +Z
        views = [
            ("3/4 FRONT-PORT", center + Vector((0.72, -0.78, 0.34)).normalized() * dist, center, "Y"),
            ("3/4 REAR-STBD", center + Vector((-0.72, 0.80, 0.32)).normalized() * dist, center, "Y"),
            ("TOP PLANFORM", center + Vector((0.0, 0.0, 1.0)) * (dist * 1.18), center, "X"),
            ("PORT PROFILE", center + Vector((1.0, 0.0, 0.05)).normalized() * (dist * 1.05), center, "Y"),
        ]

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    sheet = Image.new("RGB", (full_w, full_h), (40, 56, 78))
    draw = ImageDraw.Draw(sheet)

    tmp_panel = out_path.with_suffix(".panel.png")
    positions = [(0, 0), (panel_w, 0), (0, panel_h), (panel_w, panel_h)]

    for (title, cam_pos, target, up_axis), (px, py) in zip(views, positions):
        cam.location = cam_pos
        direction = target - cam.location
        if up_axis == "X":
            cam.rotation_euler = (0.0, 0.0, math.pi * 0.5)
        else:
            cam.rotation_euler = direction.to_track_quat("-Z", "Y").to_euler()
        scene.render.filepath = str(tmp_panel)
        bpy.ops.render.render(write_still=True)
        panel = Image.open(tmp_panel).convert("RGB")
        sheet.paste(panel, (px, py))
        draw.rectangle([px + 6, py + 6, px + 185, py + 24], fill=(15, 22, 32))
        draw.text((px + 12, py + 10), title, fill=(235, 242, 250))

    if tmp_panel.exists():
        tmp_panel.unlink()

    # Footer summary banner
    banner = f"{args.label or out_path.stem} | {total_tris:,} tris | span(X,Y,Z)={(bmax.x-bmin.x):.2f}m x {(bmax.z-bmin.z):.2f}m x {(bmax.y-bmin.y):.2f}m"
    draw.rectangle([0, full_h - 24, full_w, full_h], fill=(12, 18, 26))
    draw.text((10, full_h - 19), banner, fill=(240, 244, 248))

    sheet.save(out_path)
    print(f"[sortie-turntable] Rendered -> {out_path}")


if __name__ == "__main__":
    main()
