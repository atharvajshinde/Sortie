#!/usr/bin/env python3
"""Headless Blender 5.x 3D glass-cockpit assembler & preprocessor for Sortie
(PLAN.md §6.1-6.3, docs/decisions.md D-052).

Assembles verified CC-BY 4.0 artist hardware components into per-aircraft
first-person `cockpit_high.glb` and `cockpit_potato.glb` assets:
  - Ejection seat (lm9241221, CC-BY 4.0) — 30 deg recline on F-16C, 15 deg on F-15C/F/A-18C
  - HOTAS flight stick (PQuijano, CC-BY 4.0) — right sidestick on F-16C, center stick on F-15C/F/A-18C
  - HOTAS throttle grips (RightRudder_LeftStick, CC-BY 4.0) — port console rail
  - Glass-cockpit MFD bezels, standby gauges & ICP stack (TonyWony, CC-BY 4.0)
  - Ergonomic fighter cockpit shell: anti-glare shield, angled side consoles,
    HUD projector & combiner stanchions, canopy sill & bow/frame
  - Separated animated pivots: `stick`, `throttle`, `pedals`, `canopy`
  - Clean [0, 1]^2 UV-mapped display quads for M5 live symbology:
    `hud_combiner`, `mfd_L`, `mfd_R`, `rwr`, `ded`
  - Empty: `eye_point_cockpit`

Budgets strictly enforced:
  30-60k tris, <= 6 materials/draw calls, 2048^2 High / 1024^2 Potato.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import bpy
import bmesh
from mathutils import Euler, Matrix, Vector

sys.path.insert(0, str(Path(__file__).resolve().parent))
import preprocess_aircraft as pa


COCKPIT_PROFILES = {
    "f16c": {
        "display_name": "F-16C Block 50 Glass Cockpit",
        "seat_recline_deg": 28.0,
        "sidestick": True,
        "canopy_arch": False,  # F-16C signature frameless bubble canopy (rear hoop only)
        "hud_y": -0.66,
        "hud_z": 0.94,
        "eye": (0.0, -0.04, 0.92),
    },
    "f15c": {
        "display_name": "F-15C Eagle Cockpit",
        "seat_recline_deg": 15.0,
        "sidestick": False,
        "canopy_arch": True,
        "hud_y": -0.68,
        "hud_z": 0.95,
        "eye": (0.0, -0.02, 0.93),
    },
    "fa18c": {
        "display_name": "F/A-18C Hornet Glass Cockpit",
        "seat_recline_deg": 16.0,
        "sidestick": False,
        "canopy_arch": True,
        "hud_y": -0.66,
        "hud_z": 0.94,
        "eye": (0.0, -0.02, 0.92),
    },
}


def parse_args() -> argparse.Namespace:
    argv = sys.argv
    argv = argv[argv.index("--") + 1 :] if "--" in argv else []
    p = argparse.ArgumentParser()
    p.add_argument("--aircraft", required=True, choices=list(COCKPIT_PROFILES.keys()))
    p.add_argument("--seat", required=True, help="Path to CC-BY ejection seat .glb")
    p.add_argument("--stick", required=True, help="Path to CC-BY flight stick .glb")
    p.add_argument("--throttle", required=True, help="Path to CC-BY throttle grips .glb")
    p.add_argument("--avionics", required=True, help="Path to CC-BY avionics pack .glb")
    p.add_argument("--out-dir", required=True)
    p.add_argument("--tier", choices=["high", "potato", "both"], default="both")
    return p.parse_args(argv)


def make_pbr_mat(
    name: str,
    rgba: Tuple[float, float, float, float],
    roughness: float = 0.65,
    metallic: float = 0.15,
    alpha: float = 1.0,
) -> bpy.types.Material:
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = rgba
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = metallic
    if alpha < 0.99:
        bsdf.inputs["Alpha"].default_value = alpha
        if hasattr(mat, "blend_method"):
            mat.blend_method = "BLEND"
    return mat


def import_component(
    path: Path,
    name: str,
    max_tris: int,
    rot_deg: Tuple[float, float, float],
    exclude_substrings: Tuple[str, ...] = (),
    clip_bottom_frac: float = 0.0,
) -> bpy.types.Object:
    before = set(bpy.data.objects)
    pa.import_source(path)
    added = [o for o in bpy.data.objects if o not in before]
    meshes = []
    for o in added:
        if o.type == "MESH" and len(o.data.polygons) > 0:
            nl = o.name.lower()
            mat_names = " ".join(m.name.lower() for m in o.data.materials if m)
            if any(ex in nl or ex in mat_names for ex in exclude_substrings):
                bpy.data.objects.remove(o, do_unlink=True)
            else:
                meshes.append(o)
        else:
            bpy.data.objects.remove(o, do_unlink=True)

    if not meshes:
        raise RuntimeError(f"No meshes kept from {path}")

    rot_mat = Euler(tuple(math.radians(a) for a in rot_deg), "XYZ").to_matrix().to_4x4()
    for o in meshes:
        mat = rot_mat @ o.matrix_world.copy()
        o.parent = None
        if o.data.users > 1:
            o.data = o.data.copy()
        o.data.transform(mat)
        o.matrix_world = Matrix.Identity(4)

    if len(meshes) > 1:
        bpy.ops.object.select_all(action="DESELECT")
        for o in meshes:
            o.select_set(True)
        bpy.context.view_layer.objects.active = meshes[0]
        bpy.ops.object.join()
        obj = bpy.context.view_layer.objects.active
    else:
        obj = meshes[0]

    obj.name = name
    obj.data.name = name

    # Optional clip of tabletop display stand (e.g. stick base plate)
    if clip_bottom_frac > 0.0:
        bm = bmesh.new()
        bm.from_mesh(obj.data)
        zs = [v.co.z for v in bm.verts]
        z_cut = min(zs) + clip_bottom_frac * (max(zs) - min(zs))
        del_faces = [f for f in bm.faces if f.calc_center_median().z < z_cut]
        if del_faces and len(del_faces) < len(bm.faces):
            bmesh.ops.delete(bm, geom=del_faces, context="FACES")
            bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
        bm.to_mesh(obj.data)
        bm.free()
        obj.data.update()

    pa.clean_mesh_attributes([obj])

    if len(obj.data.polygons) > max_tris:
        pa.decimate_scene_to_target([obj], max_tris, lock_borders=False)

    return obj


def fit_and_place(
    obj: bpy.types.Object,
    target_height_or_span: float,
    axis: int,
    anchor: str,
    world_pos: Vector,
    extra_rot_deg: Tuple[float, float, float] = (0.0, 0.0, 0.0),
    bake_into_mesh: bool = True,
) -> Tuple[Vector, Vector]:
    """Scales `obj` so its extent along `axis` (0=X,1=Y,2=Z) equals `target_height_or_span`,
    places its `anchor` ('bottom_center' or 'center') at `world_pos`, and applies `extra_rot_deg`.
    When `bake_into_mesh=False`, `obj.location` is left at `world_pos` as an animation pivot!
    """
    verts = [v.co for v in obj.data.vertices]
    bmin, bmax = pa.bbox_of_verts(verts)
    ext = bmax - bmin
    s = target_height_or_span / max(ext[axis], 1e-5)
    if anchor == "bottom_center":
        anc = Vector((0.5 * (bmin.x + bmax.x), 0.5 * (bmin.y + bmax.y), bmin.z))
    else:
        anc = 0.5 * (bmin + bmax)

    rot = Euler(tuple(math.radians(a) for a in extra_rot_deg), "XYZ").to_matrix().to_4x4()
    local_xform = rot @ Matrix.Scale(s, 4) @ Matrix.Translation(-anc)
    obj.data.transform(local_xform)
    obj.data.update()

    if bake_into_mesh:
        obj.data.transform(Matrix.Translation(world_pos))
        obj.data.update()
        obj.location = Vector((0.0, 0.0, 0.0))
    else:
        obj.location = world_pos

    new_verts = [v.co + obj.location for v in obj.data.vertices]
    return pa.bbox_of_verts(new_verts)


def build_cockpit_shell(profile: dict, mat_shell: bpy.types.Material, mat_metal: bpy.types.Material) -> Tuple[bpy.types.Object, bpy.types.Object, bpy.types.Object]:
    """Builds the fighter cockpit tub (glare shield, main instrument panel backing,
    angled side consoles, floorwell, rear bulkhead, HUD optical combiner frame),
    plus separated `pedals` and `canopy` frame pivots.
    Coordinates in Blender space: -Y forward, +Z up, +X port (left).
    """
    shell_me = bpy.data.meshes.new("cockpit_shell")
    bm = bmesh.new()

    def add_box(center: Tuple[float, float, float], size: Tuple[float, float, float], rot_deg: Tuple[float, float, float] = (0, 0, 0), mat_idx: int = 0) -> None:
        m = (
            Matrix.Translation(Vector(center))
            @ Euler(tuple(math.radians(a) for a in rot_deg), "XYZ").to_matrix().to_4x4()
            @ Matrix.Diagonal((size[0], size[1], size[2], 1.0))
        )
        res = bmesh.ops.create_cube(bm, size=1.0, matrix=m)
        for v in res["verts"]:
            for f in v.link_faces:
                f.material_index = mat_idx

    # Floor & footwell
    add_box((0.0, -0.35, 0.02), (0.86, 1.45, 0.04))
    # Rear armor bulkhead behind ejection seat
    add_box((0.0, 0.36, 0.56), (0.88, 0.06, 1.08))
    # Outer fuselage sidewalls / canopy sills (port +X and starboard -X)
    for sign in (1.0, -1.0):
        add_box((sign * 0.45, -0.30, 0.44), (0.05, 1.48, 0.78))
        # Rounded/beveled canopy sill rail along top edge
        add_box((sign * 0.43, -0.30, 0.82), (0.07, 1.48, 0.045), mat_idx=1)
        # Angled interior switch consoles (port & starboard)
        add_box((sign * 0.33, -0.22, 0.44), (0.22, 1.08, 0.24), rot_deg=(0.0, sign * -10.0, 0.0))
        # Raised avionics switchbank panel strips on consoles
        add_box((sign * 0.33, -0.22, 0.565), (0.18, 0.96, 0.02), rot_deg=(0.0, sign * -10.0, 0.0), mat_idx=1)

    # Main instrument panel bulkhead & sloped glare shield (anti-glare coaming)
    add_box((0.0, -0.76, 0.46), (0.82, 0.14, 0.72))
    # Center avionics pedestal (below ICP)
    add_box((0.0, -0.68, 0.32), (0.20, 0.22, 0.42))
    # Glare shield hood overarching the panel (beveled/tapered profile)
    add_box((0.0, -0.74, 0.805), (0.84, 0.30, 0.048), rot_deg=(-4.0, 0.0, 0.0))
    # Angled side glare-shield cheeks
    for sign in (1.0, -1.0):
        add_box((sign * 0.38, -0.72, 0.77), (0.12, 0.28, 0.05), rot_deg=(-4.0, sign * -22.0, 0.0))
    # Forward nose deck visible ahead of HUD
    add_box((0.0, -1.24, 0.71), (0.74, 0.78, 0.09), rot_deg=(-9.0, 0.0, 0.0))

    # HUD optical projector box & twin angled combiner stanchions (metal)
    hud_y = profile["hud_y"]
    hud_z = profile["hud_z"]
    add_box((0.0, hud_y - 0.03, hud_z - 0.115), (0.18, 0.14, 0.06), mat_idx=1)
    for sign in (1.0, -1.0):
        add_box((sign * 0.100, hud_y, hud_z - 0.005), (0.012, 0.022, 0.205), rot_deg=(-14.0, 0.0, 0.0), mat_idx=1)
    # Top crossbar of HUD combiner frame
    add_box((0.0, hud_y - 0.024, hud_z + 0.095), (0.212, 0.016, 0.010), mat_idx=1)

    # Left/right MFD bezel surrounds with framed depth & RWR / DED eyebrow housings
    for sign in (1.0, -1.0):
        add_box((sign * 0.205, -0.680, 0.565), (0.175, 0.036, 0.175), rot_deg=(12.0, 0.0, 0.0), mat_idx=1)
    # Eyebrow RWR housing (port) & DED housing (starboard)
    add_box((0.225, -0.690, 0.725), (0.105, 0.036, 0.105), rot_deg=(10.0, 0.0, -10.0), mat_idx=1)
    add_box((-0.215, -0.690, 0.725), (0.132, 0.036, 0.068), rot_deg=(10.0, 0.0, 10.0), mat_idx=1)

    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bm.to_mesh(shell_me)
    bm.free()
    shell_me.materials.append(mat_shell)
    shell_me.materials.append(mat_metal)
    shell_me.update()
    shell_obj = bpy.data.objects.new("cockpit_shell", shell_me)
    bpy.context.scene.collection.objects.link(shell_obj)

    # Separated `pedals` pivot
    ped_me = bpy.data.meshes.new("pedals")
    bm = bmesh.new()
    for sign in (1.0, -1.0):
        m = Matrix.Translation(Vector((sign * 0.15, 0.0, 0.05))) @ Matrix.Diagonal((0.085, 0.025, 0.14, 1.0))
        bmesh.ops.create_cube(bm, size=1.0, matrix=m)
        m_arm = Matrix.Translation(Vector((sign * 0.15, -0.04, 0.12))) @ Matrix.Diagonal((0.02, 0.02, 0.18, 1.0))
        bmesh.ops.create_cube(bm, size=1.0, matrix=m_arm)
    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    bm.to_mesh(ped_me)
    bm.free()
    ped_me.materials.append(mat_metal)
    ped_obj = bpy.data.objects.new("pedals", ped_me)
    ped_obj.location = Vector((0.0, -0.82, 0.14))
    bpy.context.scene.collection.objects.link(ped_obj)

    # Separated `canopy` frame pivot (rear hinge at bulkhead top; windscreen arch on F-15C/F/A-18C)
    can_me = bpy.data.meshes.new("canopy")
    bm = bmesh.new()

    def add_arch(y_pos: float, z_base: float, radius_x: float, radius_z: float, tilt_deg: float, thick: float) -> None:
        segs = 20
        rot_x = Matrix.Rotation(math.radians(tilt_deg), 4, "X")
        prev = None
        for i in range(segs + 1):
            a = math.pi * (i / segs)
            cx = radius_x * math.cos(a)
            cz = radius_z * math.sin(a)
            ring_pts = [
                Vector((cx, -thick, cz)),
                Vector((cx * 0.93, -thick, cz * 0.93)),
                Vector((cx * 0.93, thick, cz * 0.93)),
                Vector((cx, thick, cz)),
            ]
            ring = [bm.verts.new(Vector((0.0, y_pos, z_base)) + (rot_x @ p)) for p in ring_pts]
            if prev is not None:
                for k in range(4):
                    nk = (k + 1) % 4
                    bm.faces.new((prev[k], prev[nk], ring[nk], ring[k]))
            prev = ring

    # Pivot of canopy sits at rear hinge (0, 0.34, 0.82)
    # Canopy sill rails in canopy-local coords
    for sign in (1.0, -1.0):
        m = Matrix.Translation(Vector((sign * 0.43, -0.58, 0.015))) @ Matrix.Diagonal((0.032, 1.24, 0.032, 1.0))
        bmesh.ops.create_cube(bm, size=1.0, matrix=m)
    # Rear canopy hoop (all jets)
    add_arch(0.0, 0.0, 0.44, 0.44, 10.0, 0.025)
    # Forward windscreen arch bow on F-15C and F/A-18C (positioned cleanly above HUD sightline);
    # F-16C keeps its signature unobstructed frameless bubble canopy!
    if profile["canopy_arch"]:
        add_arch(-0.78, 0.04, 0.43, 0.44, -22.0, 0.020)

    bmesh.ops.triangulate(bm, faces=bm.faces[:])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bm.to_mesh(can_me)
    bm.free()
    can_me.materials.append(mat_metal)
    can_obj = bpy.data.objects.new("canopy", can_me)
    can_obj.location = Vector((0.0, 0.34, 0.82))
    bpy.context.scene.collection.objects.link(can_obj)

    return shell_obj, ped_obj, can_obj


def create_uv_display_quad(
    name: str,
    width_m: float,
    height_m: float,
    location: Vector,
    rot_deg: Tuple[float, float, float],
    material: bpy.types.Material,
) -> bpy.types.Object:
    """Clean 2-triangle [0,1]^2 UV-mapped display quad facing +Y (aft toward pilot eye)."""
    me = bpy.data.meshes.new(name)
    bm = bmesh.new()
    hw, hh = 0.5 * width_m, 0.5 * height_m
    v0 = bm.verts.new((-hw, 0.0, -hh))
    v1 = bm.verts.new((hw, 0.0, -hh))
    v2 = bm.verts.new((hw, 0.0, hh))
    v3 = bm.verts.new((-hw, 0.0, hh))
    # Normal faces +Y; pilot looking along -Y has port (+X) on left -> u=0 at +X, u=1 at -X
    f = bm.faces.new((v1, v0, v3, v2))
    bmesh.ops.triangulate(bm, faces=[f])
    uv_layer = bm.loops.layers.uv.new("UVMap")
    for face in bm.faces:
        for loop in face.loops:
            x, _, z = loop.vert.co
            loop[uv_layer].uv = (0.0 if x > 0.0 else 1.0, 0.0 if z < 0.0 else 1.0)
    bm.to_mesh(me)
    bm.free()
    me.materials.append(material)
    me.update()
    obj = bpy.data.objects.new(name, me)
    obj.location = location
    obj.rotation_euler = Euler(tuple(math.radians(a) for a in rot_deg), "XYZ")
    bpy.context.scene.collection.objects.link(obj)
    return obj


def build_tier(args: argparse.Namespace, profile: dict, tier: str) -> dict:
    pa.clear_scene()
    potato = tier == "potato"
    # Potato's whole frame is 150,000 triangles, and the seat is behind the eye.
    most = (
        {"seat": 5500, "avionics": 8000, "stick": 2600, "throttle": 2500}
        if potato
        else {"seat": 20000, "avionics": 9000, "stick": 5500, "throttle": 8000}
    )

    # 1. Import verified CC-BY 4.0 hardware components with exact inspected orientations
    #    Seat faces +X -> rotate -90 deg Z to face -Y forward; recline backward (+X pitch in Blender!)
    seat_obj = import_component(
        Path(args.seat), "ejection_seat", max_tris=most["seat"], rot_deg=(0.0, 0.0, -90.0)
    )
    fit_and_place(
        seat_obj,
        target_height_or_span=1.12,
        axis=2,
        anchor="bottom_center",
        world_pos=Vector((0.0, 0.04, 0.06)),
        extra_rot_deg=(-profile["seat_recline_deg"], 0.0, 0.0),
        bake_into_mesh=True,
    )

    #    Avionics pack faces -Y -> rotate 180 deg Z to face +Y (toward pilot eye);
    #    exclude iPad & oversized G1000 displays so standby round gauges + ICP/radio stack
    #    sit crisply in the center panel while our dedicated MFD/RWR/DED display quads remain unobstructed.
    avionics_obj = import_component(
        Path(args.avionics),
        "avionics_panel",
        max_tris=most["avionics"],
        rot_deg=(0.0, 0.0, 180.0),
        exclude_substrings=("ipad", "tablet", "screen_pad", "g1000"),
    )
    fit_and_place(
        avionics_obj,
        target_height_or_span=0.30,
        axis=0,
        anchor="center",
        world_pos=Vector((0.0, -0.665, 0.65)),
        extra_rot_deg=(12.0, 0.0, 0.0),
        bake_into_mesh=True,
    )

    #    Flight stick trigger currently faces +Y -> rotate 180 deg Z so trigger faces -Y forward;
    #    clip tabletop display stand (bottom 15%) and keep object origin at bottom gimbal pivot!
    stick_obj = import_component(
        Path(args.stick),
        "stick",
        max_tris=most["stick"],
        rot_deg=(0.0, 0.0, 180.0),
        clip_bottom_frac=0.14,
    )
    stick_pos = Vector((-0.31, -0.32, 0.50)) if profile["sidestick"] else Vector((0.0, -0.44, 0.24))
    fit_and_place(
        stick_obj,
        target_height_or_span=0.22 if profile["sidestick"] else 0.34,
        axis=2,
        anchor="bottom_center",
        world_pos=stick_pos,
        extra_rot_deg=(6.0, 0.0, 0.0),
        bake_into_mesh=False,
    )

    #    Throttle grips already face -Y forward; place on port (+X) console rail as animated pivot
    throttle_obj = import_component(
        Path(args.throttle), "throttle", max_tris=most["throttle"], rot_deg=(0.0, 0.0, 0.0)
    )
    fit_and_place(
        throttle_obj,
        target_height_or_span=0.14,
        axis=0,
        anchor="bottom_center",
        world_pos=Vector((0.31, -0.36, 0.56)),
        extra_rot_deg=(0.0, 0.0, 0.0),
        bake_into_mesh=False,
    )

    # 2. Build tailored cockpit tub shell, pedals, and canopy bow
    mat_shell = make_pbr_mat("mat_cockpit_tub", (0.045, 0.050, 0.058, 1.0), roughness=0.78, metallic=0.10)
    mat_metal = make_pbr_mat("mat_cockpit_metal", (0.11, 0.12, 0.14, 1.0), roughness=0.45, metallic=0.65)
    shell_obj, ped_obj, can_obj = build_cockpit_shell(profile, mat_shell, mat_metal)

    # 3. Consolidate all opaque hardware materials into <= 3 materials (leaving room for HUD + displays = <= 5 total!)
    all_hw = [shell_obj, seat_obj, avionics_obj, stick_obj, throttle_obj, ped_obj, can_obj]
    # Ensure every mesh has a UV layer before atlas packing
    for o in all_hw:
        if len(o.data.uv_layers) == 0:
            bpy.ops.object.select_all(action="DESELECT")
            o.select_set(True)
            bpy.context.view_layer.objects.active = o
            bpy.ops.object.mode_set(mode="EDIT")
            bpy.ops.mesh.select_all(action="SELECT")
            bpy.ops.uv.smart_project(angle_limit=math.radians(66.0), island_margin=0.01)
            bpy.ops.object.mode_set(mode="OBJECT")

    mat_info = pa.consolidate_materials(
        all_hw,
        max_materials=3,
        max_tex=1024 if potato else 2048,
        max_orm=512 if potato else 1024,
        potato=potato,
    )

    # Merge static cockpit tub parts (`shell_obj`, `seat_obj`, `avionics_obj`) into `cockpit_tub`
    bpy.ops.object.select_all(action="DESELECT")
    for o in (shell_obj, seat_obj, avionics_obj):
        o.select_set(True)
    bpy.context.view_layer.objects.active = shell_obj
    bpy.ops.object.join()
    tub_obj = bpy.context.view_layer.objects.active
    tub_obj.name = "cockpit_tub"
    tub_obj.data.name = "cockpit_tub"

    # 4. Create clean [0,1]^2 UV-mapped glass-cockpit display quads (2 materials: HUD glass + MFD/RWR/DED)
    mat_hud = make_pbr_mat("mat_hud_combiner", (0.10, 0.92, 0.34, 1.0), roughness=0.08, metallic=0.0, alpha=0.22)
    mat_disp = make_pbr_mat("mat_cockpit_display", (0.03, 0.11, 0.05, 1.0), roughness=0.14, metallic=0.0, alpha=1.0)

    hud_y = profile["hud_y"]
    hud_z = profile["hud_z"]
    hud_q = create_uv_display_quad("hud_combiner", 0.185, 0.185, Vector((0.0, hud_y, hud_z)), (-14.0, 0.0, 0.0), mat_hud)
    mfd_l = create_uv_display_quad("mfd_L", 0.145, 0.145, Vector((0.205, -0.658, 0.565)), (12.0, 0.0, 0.0), mat_disp)
    mfd_r = create_uv_display_quad("mfd_R", 0.145, 0.145, Vector((-0.205, -0.658, 0.565)), (12.0, 0.0, 0.0), mat_disp)
    rwr_q = create_uv_display_quad("rwr", 0.088, 0.088, Vector((0.225, -0.668, 0.725)), (10.0, 0.0, -10.0), mat_disp)
    ded_q = create_uv_display_quad("ded", 0.115, 0.052, Vector((-0.215, -0.668, 0.725)), (10.0, 0.0, 10.0), mat_disp)

    # 5. Parent everything under `cockpit_root` + attach `eye_point_cockpit`
    root = bpy.data.objects.new("cockpit_root", None)
    bpy.context.scene.collection.objects.link(root)

    for o in (tub_obj, stick_obj, throttle_obj, ped_obj, can_obj, hud_q, mfd_l, mfd_r, rwr_q, ded_q):
        o.parent = root

    eye_emp = bpy.data.objects.new("eye_point_cockpit", None)
    eye_emp.empty_display_type = "PLAIN_AXES"
    eye_emp.empty_display_size = 0.12
    eye_emp.location = Vector(profile["eye"])
    eye_emp.parent = root
    bpy.context.scene.collection.objects.link(eye_emp)

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    out_glb = out_dir / f"{args.aircraft}_cockpit_{tier}.glb"
    pa.export_glb(out_glb)
    stats = pa.inspect_exported_glb(out_glb)
    return {"tier": tier, "path": str(out_glb), "materials_info": mat_info, "stats": stats}


def main() -> None:
    args = parse_args()
    profile = COCKPIT_PROFILES[args.aircraft]
    tiers = ["high", "potato"] if args.tier == "both" else [args.tier]
    report = {"aircraft": args.aircraft, "display_name": profile["display_name"], "tiers": {}}
    for t in tiers:
        report["tiers"][t] = build_tier(args, profile, t)
        s = report["tiers"][t]["stats"]
        print(
            f"[sortie-cockpit] {args.aircraft} [{t}]: {s['triangles']} tris, {s['materials']} mats, "
            f"{s['primitives_draw_calls']} prims, {s['file_bytes']//1024} KB"
        )
    rep = Path(args.out_dir) / f"{args.aircraft}_cockpit_report.json"
    rep.write_text(json.dumps(report, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
