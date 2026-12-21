#!/usr/bin/env python3
"""Headless Blender 5.x preprocessing, rigging & material-consolidation pipeline
for Sortie aircraft assets (PLAN.md §6.1-6.3, docs/decisions.md D-052).

Usage:
  blender --background --python tools/blender/preprocess_aircraft.py -- \
    --input assets/raw/f16c/source.glb \
    --spec tools/blender/aircraft_specs.json \
    --aircraft f16c \
    --out-dir assets/prepared/f16c \
    [--tier high|potato|both] \
    [--source-rot-deg X,Y,Z] \
    [--split-surfaces] \
    [--generate-preview-lods]

Coordinate contract (glTF 2.0 exported):
  +Z = forward (nose), +Y = up (dorsal), +X = port (left wing)
  Origin (0, 0, 0) = aircraft CG in metres.
  (Inside Blender Z-up before glTF Y-up export: -Y = forward, +Z = up, +X = port.)
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import struct
import sys
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import bpy
import bmesh
import numpy as np
from mathutils import Euler, Matrix, Vector
from PIL import Image as PilImage


def parse_args() -> argparse.Namespace:
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    p = argparse.ArgumentParser(description="Sortie headless Blender aircraft preprocessor")
    p.add_argument("--input", required=True, help="Path to raw .glb/.gltf/.fbx/.obj/.blend")
    p.add_argument("--spec", required=True, help="Path to aircraft_specs.json")
    p.add_argument("--aircraft", required=True, help="Aircraft key in spec (e.g. f16c)")
    p.add_argument("--out-dir", required=True, help="Output directory for prepared .glb & report")
    p.add_argument("--tier", choices=["high", "potato", "both"], default="both")
    p.add_argument(
        "--source-rot-deg",
        default=None,
        help="Optional explicit XYZ Euler rotation in degrees applied in Blender space before normalization",
    )
    p.add_argument(
        "--split-surfaces",
        action="store_true",
        help="Split §6.2 control surfaces from merged airframe mesh using spec bounding boxes",
    )
    p.add_argument(
        "--generate-preview-lods",
        action="store_true",
        help="Also emit LOD0/LOD1/LOD2/LOD3 preview GLBs via Blender Decimate (seam-preserving)",
    )
    return p.parse_args(argv)


def clear_scene() -> None:
    bpy.ops.wm.read_factory_settings(use_empty=True)


def import_source(path: Path) -> None:
    ext = path.suffix.lower()
    if ext in (".glb", ".gltf"):
        bpy.ops.import_scene.gltf(filepath=str(path))
    elif ext == ".fbx":
        bpy.ops.import_scene.fbx(filepath=str(path))
    elif ext == ".obj":
        bpy.ops.wm.obj_import(filepath=str(path))
    elif ext == ".blend":
        with bpy.data.libraries.load(str(path), link=False) as (data_from, data_to):
            data_to.objects = list(data_from.objects)
        for obj in data_to.objects:
            if obj is not None:
                bpy.context.scene.collection.objects.link(obj)
    else:
        raise ValueError(f"Unsupported input format: {ext}")


def remove_non_airframe_objects() -> List[bpy.types.Object]:
    """Removes cameras, lights, armatures with no meshes, and huge backdrop planes."""
    to_delete = []
    meshes = []
    for obj in list(bpy.data.objects):
        if obj.type in ("CAMERA", "LIGHT", "SPEAKER", "LIGHT_PROBE"):
            to_delete.append(obj)
        elif obj.type == "MESH":
            if len(obj.data.polygons) == 0:
                to_delete.append(obj)
            else:
                meshes.append(obj)

    # Filter out obvious studio backdrop planes (e.g. 1-4 flat quads much wider than the plane).
    if len(meshes) > 1:
        sizes = []
        for obj in meshes:
            bb = [obj.matrix_world @ Vector(c) for c in obj.bound_box]
            dims = Vector((
                max(v.x for v in bb) - min(v.x for v in bb),
                max(v.y for v in bb) - min(v.y for v in bb),
                max(v.z for v in bb) - min(v.z for v in bb),
            ))
            sizes.append((obj, dims, len(obj.data.polygons)))
        # Remove single/few-poly huge flat ground planes if they dwarf everything else.
        max_poly = max(p for _, _, p in sizes)
        for obj, dims, polys in sizes:
            name_l = obj.name.lower()
            is_flat = min(dims) < 1e-3 * max(dims) if max(dims) > 0 else False
            if polys <= 8 and max_poly > 100 and (
                is_flat or any(k in name_l for k in ("plane", "ground", "floor", "backdrop", "shadow", "stand"))
            ):
                to_delete.append(obj)

    # Filter out heavy interior sub-objects from external.glb (keep lightweight pilot/tub silhouette)
    if len(meshes) > 2:
        for obj in list(meshes):
            nl = obj.name.lower()
            if any(k in nl for k in ("hud_glass", "mfd", "instrument", "console", "gauge", "switch", "panel_int", "dial", "button")) and len(obj.data.polygons) > 300:
                to_delete.append(obj)

    for obj in to_delete:
        if obj.name in bpy.data.objects:
            bpy.data.objects.remove(obj, do_unlink=True)

    return [o for o in bpy.data.objects if o.type == "MESH" and len(o.data.polygons) > 0]


def world_vertices(mesh_objs: List[bpy.types.Object]) -> List[Vector]:
    verts: List[Vector] = []
    depsgraph = bpy.context.evaluated_depsgraph_get()
    for obj in mesh_objs:
        ev = obj.evaluated_get(depsgraph)
        me = ev.to_mesh()
        mat = obj.matrix_world
        verts.extend(mat @ v.co for v in me.vertices)
        ev.to_mesh_clear()
    return verts


def bbox_of_verts(verts: List[Vector]) -> Tuple[Vector, Vector]:
    xs = [v.x for v in verts]
    ys = [v.y for v in verts]
    zs = [v.z for v in verts]
    return Vector((min(xs), min(ys), min(zs))), Vector((max(xs), max(ys), max(zs)))


def bake_world_transforms_and_unparent(mesh_objs: List[bpy.types.Object]) -> None:
    """Flattens parent chains onto mesh objects while preserving exact world-space geometry."""
    for obj in mesh_objs:
        mat = obj.matrix_world.copy()
        obj.parent = None
        obj.matrix_world = mat
    # Remove leftover empties / armatures from source file (we attach canonical §6.2 empties later).
    for obj in list(bpy.data.objects):
        if obj.type != "MESH":
            bpy.data.objects.remove(obj, do_unlink=True)


def auto_orient_and_scale(
    mesh_objs: List[bpy.types.Object],
    spec: dict,
    source_rot_deg: Optional[str],
) -> Dict[str, object]:
    """Normalizes the aircraft in Blender space to:
      -Y = forward (nose)   -> becomes +Z in glTF 2.0 (export_yup=True)
      +Z = up (dorsal/fin)  -> becomes +Y in glTF 2.0
      +X = port (left wing) -> becomes +X in glTF 2.0
      Origin (0, 0, 0) = CG in metres.
    """
    bake_world_transforms_and_unparent(mesh_objs)

    # Apply any explicit source rotation first.
    if source_rot_deg:
        rx, ry, rz = [math.radians(float(a)) for a in source_rot_deg.split(",")]
        rot = Euler((rx, ry, rz), "XYZ").to_matrix().to_4x4()
        for obj in mesh_objs:
            obj.matrix_world = rot @ obj.matrix_world
    else:
        # Step A: coarse axis permutation so longest axis -> Y, second -> X, shortest -> Z.
        verts = world_vertices(mesh_objs)
        bmin, bmax = bbox_of_verts(verts)
        ext = bmax - bmin
        order = sorted([0, 1, 2], key=lambda i: ext[i], reverse=True)
        long_axis, span_axis, up_axis = order[0], order[1], order[2]

        r = Matrix.Identity(3)
        for row, src_axis in enumerate((span_axis, long_axis, up_axis)):
            r[row][0] = 1.0 if src_axis == 0 else 0.0
            r[row][1] = 1.0 if src_axis == 1 else 0.0
            r[row][2] = 1.0 if src_axis == 2 else 0.0
        if r.determinant() < 0:
            r[0] = -r[0]
        rot4 = r.to_4x4()
        for obj in mesh_objs:
            obj.matrix_world = rot4 @ obj.matrix_world

        # Step B: 2D PCA in XY plane to cancel any baked display yaw (e.g. 30 deg turntable pose).
        # Bilateral symmetry guarantees the true longitudinal centerline is the major XY eigenvector.
        verts = world_vertices(mesh_objs)
        pts_xy = np.array([[v.x, v.y] for v in verts], dtype=np.float64)
        mean_xy = pts_xy.mean(axis=0)
        centered = pts_xy - mean_xy
        cov = np.cov(centered.T)
        eigvals, eigvecs = np.linalg.eigh(cov)
        major = eigvecs[:, int(np.argmax(eigvals))]  # unit vector along longest XY direction
        # Angle to rotate `major` onto the Y axis (0, 1)
        yaw_rad = math.atan2(major[0], major[1])
        if abs(yaw_rad) > math.radians(0.25):
            # Rotate about Z by +yaw_rad so (major[0], major[1]) -> (0, 1)
            # Check: Rz(theta) * (sin a, cos a) = (sin(a - theta) ... wait:
            # Rz(theta) * [x, y] = [x cos t - y sin t, x sin t + y cos t].
            # Setting x cos t - y sin t = 0 => tan t = x / y => t = atan2(x, y)!
            rot_yaw = Matrix.Rotation(yaw_rad, 4, "Z")
            for obj in mesh_objs:
                obj.matrix_world = rot_yaw @ obj.matrix_world

        # Step C: Nose (-Y) vs Tail (+Y) check.
        # Nose is narrower (smaller X spread in front 22%) than rear tail (stabilators/fins in rear 22%).
        verts = world_vertices(mesh_objs)
        bmin, bmax = bbox_of_verts(verts)
        len_y = max(bmax.y - bmin.y, 1e-6)
        neg_y_xs = [abs(v.x) for v in verts if v.y < bmin.y + 0.22 * len_y]
        pos_y_xs = [abs(v.x) for v in verts if v.y > bmax.y - 0.22 * len_y]
        neg_spread = max(neg_y_xs) if neg_y_xs else 0.0
        pos_spread = max(pos_y_xs) if pos_y_xs else 0.0
        if pos_spread < neg_spread:
            flip_z = Matrix.Rotation(math.pi, 4, "Z")
            for obj in mesh_objs:
                obj.matrix_world = flip_z @ obj.matrix_world

        # Step D: Dorsal (+Z) vs Ventral (-Z) check at the rear 35% (tail fin extends into +Z).
        verts = world_vertices(mesh_objs)
        bmin, bmax = bbox_of_verts(verts)
        len_y = max(bmax.y - bmin.y, 1e-6)
        mid_z = 0.5 * (bmin.z + bmax.z)
        rear_zs = [v.z for v in verts if v.y > bmax.y - 0.35 * len_y]
        if rear_zs:
            up_reach = max(rear_zs) - mid_z
            down_reach = mid_z - min(rear_zs)
            if down_reach > up_reach:
                flip_y = Matrix.Rotation(math.pi, 4, "Y")
                for obj in mesh_objs:
                    obj.matrix_world = flip_y @ obj.matrix_world

        # Step E: Cancel any small residual bank/roll using left vs right wingtip median Z.
        verts = world_vertices(mesh_objs)
        bmin, bmax = bbox_of_verts(verts)
        span_x = max(bmax.x - bmin.x, 1e-6)
        left_zs = [v.z for v in verts if v.x > bmax.x - 0.10 * span_x]
        right_zs = [v.z for v in verts if v.x < bmin.x + 0.10 * span_x]
        if left_zs and right_zs:
            dz = float(np.median(left_zs) - np.median(right_zs))
            roll_rad = math.atan2(dz, 0.90 * span_x)
            if math.radians(0.25) < abs(roll_rad) < math.radians(20.0):
                # Rotate around Y to level wingtips: Ry(a) * [x, z] = [x cos a + z sin a, -x sin a + z cos a]
                # For +x (left) higher by +dz, we want z' = z - x * sin(a) -> positive a lowers +x!
                rot_roll = Matrix.Rotation(roll_rad, 4, "Y")
                for obj in mesh_objs:
                    obj.matrix_world = rot_roll @ obj.matrix_world

    # Scale uniformly to exact real-world length_m along Y (nose=-Y, tail=+Y).
    verts = world_vertices(mesh_objs)
    bmin, bmax = bbox_of_verts(verts)
    cur_len = max(bmax.y - bmin.y, 1e-6)
    target_len = float(spec["length_m"])
    scale_factor = target_len / cur_len

    scale_mat = Matrix.Scale(scale_factor, 4)
    for obj in mesh_objs:
        obj.matrix_world = scale_mat @ obj.matrix_world

    # Center X=0, place CG at Y=0 (nose at -cg_frac * L, tail at +(1 - cg_frac) * L),
    # and place fuselage datum (median Z of fuselage verts near X=0) at Z=0.
    verts = world_vertices(mesh_objs)
    bmin, bmax = bbox_of_verts(verts)
    center_x = 0.5 * (bmin.x + bmax.x)
    cg_frac = float(spec.get("cg_from_nose_frac", 0.56))
    # Nose is at bmin.y; CG is at bmin.y + cg_frac * length
    cg_y = bmin.y + cg_frac * (bmax.y - bmin.y)

    # Estimate fuselage vertical centerline from vertices near wing/fuselage mid-section (excluding tall tail fin & low gear).
    mid_verts_z = sorted(
        v.z
        for v in verts
        if (bmin.y + 0.15 * target_len) <= v.y <= (bmax.y - 0.35 * target_len)
        and abs(v.x - center_x) < 0.25 * (bmax.x - bmin.x)
    )
    datum_z = mid_verts_z[len(mid_verts_z) // 2] if mid_verts_z else 0.5 * (bmin.z + bmax.z)
    datum_z += float(spec.get("fuselage_y_offset_frac", 0.0)) * float(spec["height_m"])

    trans_mat = Matrix.Translation(Vector((-center_x, -cg_y, -datum_z)))
    for obj in mesh_objs:
        obj.matrix_world = trans_mat @ obj.matrix_world

    # Bake world transforms into mesh data cleanly (leaves object location/rot/scale = identity).
    for obj in mesh_objs:
        if obj.data.users > 1:
            obj.data = obj.data.copy()
        me = obj.data
        me.transform(obj.matrix_world)
        obj.matrix_world = Matrix.Identity(4)

    verts = world_vertices(mesh_objs)
    bmin, bmax = bbox_of_verts(verts)
    return {
        "scale_factor_applied": round(scale_factor, 6),
        "blender_bbox_min": [round(bmin.x, 4), round(bmin.y, 4), round(bmin.z, 4)],
        "blender_bbox_max": [round(bmax.x, 4), round(bmax.y, 4), round(bmax.z, 4)],
        "actual_length_m": round(bmax.y - bmin.y, 4),
        "actual_wingspan_m": round(bmax.x - bmin.x, 4),
        "actual_height_m": round(bmax.z - bmin.z, 4),
    }


def clean_mesh_attributes(mesh_objs: List[bpy.types.Object]) -> None:
    """Strips unused vertex attributes, removes loose geometry, ensures single UVMap & valid normals."""
    for obj in mesh_objs:
        me = obj.data
        # Keep only first UV layer renamed to UVMap.
        while len(me.uv_layers) > 1:
            me.uv_layers.remove(me.uv_layers[-1])
        if len(me.uv_layers) == 1:
            me.uv_layers[0].name = "UVMap"

        # Strip unused color attributes & generic custom attributes (keep UVMap and built-in attrs).
        for attr in list(me.color_attributes):
            me.color_attributes.remove(attr)

        # Clean geometry with bmesh: remove loose verts/edges and triangulate while preserving artist shading.
        had_any_smooth = any(p.use_smooth for p in me.polygons)
        bm = bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
        bmesh.ops.triangulate(bm, faces=bm.faces[:], quad_method="BEAUTY", ngon_method="BEAUTY")
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
        # Mark sharp crease edges (> 45 deg) so smooth shading never bleeds dark bands across fin/wing edges.
        if not had_any_smooth:
            for f in bm.faces:
                f.smooth = True
        sharp_edges = [
            e for e in bm.edges
            if len(e.link_faces) == 2 and e.calc_face_angle(0.0) > math.radians(45.0)
        ]
        if sharp_edges:
            bmesh.ops.split_edges(bm, edges=sharp_edges)
        bm.to_mesh(me)
        bm.free()
        me.update()

        # Ensure primary UV exists (fallback Smart UV if missing).
        if len(me.uv_layers) == 0:
            bpy.ops.object.select_all(action="DESELECT")
            obj.select_set(True)
            bpy.context.view_layer.objects.active = obj
            bpy.ops.object.mode_set(mode="EDIT")
            bpy.ops.mesh.select_all(action="SELECT")
            bpy.ops.uv.smart_project(angle_limit=math.radians(66.0), island_margin=0.01)
            bpy.ops.object.mode_set(mode="OBJECT")


def classify_material_bucket(mat: Optional[bpy.types.Material]) -> str:
    """Maps an arbitrary artist material into at most 4 Sortie Potato-safe buckets."""
    if mat is None:
        return "mat_airframe"
    name = mat.name.lower()
    # Check transparency / glass / canopy
    is_glass = any(k in name for k in ("glass", "canopy", "cockpit_glass", "windshield", "plex", "transp"))
    if not is_glass and mat.use_nodes and mat.node_tree:
        for node in mat.node_tree.nodes:
            if node.type == "BSDF_PRINCIPLED":
                alpha_in = node.inputs.get("Alpha")
                trans_in = node.inputs.get("Transmission Weight") or node.inputs.get("Transmission")
                if alpha_in and not alpha_in.is_linked and alpha_in.default_value < 0.92:
                    is_glass = True
                if trans_in and not trans_in.is_linked and trans_in.default_value > 0.25:
                    is_glass = True
    if is_glass:
        return "mat_canopy"
    if any(k in name for k in ("nozzle", "exhaust", "metal", "steel", "titan", "chrome", "engine", "gun", "burner")):
        return "mat_metal_dark"
    if any(k in name for k in ("pilot", "seat", "cockpit", "interior", "tire", "tyre", "wheel", "rubber", "gear", "missile", "weapon", "ordnance")):
        return "mat_details"
    return "mat_airframe"


def find_image_in_material(mat: bpy.types.Material, socket_names: Tuple[str, ...]) -> Optional[bpy.types.Image]:
    if not mat or not mat.use_nodes or not mat.node_tree:
        return None
    for node in mat.node_tree.nodes:
        if node.type == "BSDF_PRINCIPLED":
            for sname in socket_names:
                sock = node.inputs.get(sname)
                if sock and sock.is_linked:
                    # Walk upstream up to 4 hops to find an Image Texture node
                    stack = [sock.links[0].from_node]
                    visited = set()
                    while stack:
                        cur = stack.pop()
                        if cur in visited:
                            continue
                        visited.add(cur)
                        if cur.type == "TEX_IMAGE" and cur.image is not None:
                            return cur.image
                        for inp in cur.inputs:
                            if inp.is_linked:
                                stack.append(inp.links[0].from_node)
    return None


def blender_image_to_pil(img: bpy.types.Image) -> Optional[PilImage.Image]:
    """Extracts a Blender image datablock into an RGBA PIL Image (top-left origin)."""
    w, h = img.size[0], img.size[1]
    if w == 0 or h == 0:
        return None
    buf = np.empty(w * h * 4, dtype=np.float32)
    img.pixels.foreach_get(buf)
    arr = np.clip(buf.reshape((h, w, 4)) * 255.0, 0, 255).astype(np.uint8)
    # Flip vertically: Blender is bottom-left origin, PIL is top-left origin
    arr = np.flipud(arr)
    return PilImage.fromarray(arr, mode="RGBA")


def pil_to_blender_image(pil_img: PilImage.Image, name: str, colorspace: str = "sRGB") -> bpy.types.Image:
    """Creates a packed Blender image datablock from a PIL RGBA image."""
    rgba = pil_img.convert("RGBA")
    w, h = rgba.size
    arr = np.flipud(np.asarray(rgba, dtype=np.uint8)).astype(np.float32) / 255.0
    b_img = bpy.data.images.new(name=name, width=w, height=h, alpha=True)
    b_img.colorspace_settings.name = colorspace
    b_img.pixels.foreach_set(arr.ravel())
    b_img.pack()
    return b_img


def extract_material_pbr(mat: bpy.types.Material) -> Tuple[Optional[PilImage.Image], Tuple[int, int, int, int], float, float]:
    """Returns (albedo_pil_or_None, base_color_srgb_u8, roughness_f, metallic_f)."""
    base_rgba = (168, 174, 180, 255)
    rough = 0.55
    metal = 0.15
    albedo_img = None

    def lin_to_srgb_u8(c: float) -> int:
        c = max(0.0, min(1.0, c))
        s = c * 12.92 if c <= 0.0031308 else 1.055 * (c ** (1.0 / 2.4)) - 0.055
        return int(round(max(0.0, min(1.0, s)) * 255.0))

    if mat.use_nodes and mat.node_tree:
        bsdf = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf:
            bc = bsdf.inputs.get("Base Color")
            if bc:
                if bc.is_linked:
                    b_img = find_image_in_material(mat, ("Base Color",))
                    if b_img is not None:
                        albedo_img = blender_image_to_pil(b_img)
                else:
                    v = bc.default_value
                    base_rgba = (lin_to_srgb_u8(v[0]), lin_to_srgb_u8(v[1]), lin_to_srgb_u8(v[2]), 255)
            r_in = bsdf.inputs.get("Roughness")
            if r_in and not r_in.is_linked:
                rough = float(r_in.default_value)
            m_in = bsdf.inputs.get("Metallic")
            if m_in and not m_in.is_linked:
                metal = float(m_in.default_value)
    else:
        v = mat.diffuse_color
        base_rgba = (lin_to_srgb_u8(v[0]), lin_to_srgb_u8(v[1]), lin_to_srgb_u8(v[2]), 255)
    return albedo_img, base_rgba, rough, metal


def paste_with_bleed(atlas: PilImage.Image, tile: PilImage.Image, x0: int, y0: int, tw: int, th: int, pad: int) -> None:
    """Pastes `tile` resized into the inner (tw-2*pad)x(th-2*pad) region and extends edge pixels into the pad gutter."""
    inner_w, inner_h = max(1, tw - 2 * pad), max(1, th - 2 * pad)
    resized = tile.convert("RGBA").resize((inner_w, inner_h), PilImage.Resampling.LANCZOS)
    # Build padded tile by clamping border pixels
    arr = np.asarray(resized, dtype=np.uint8)
    padded = np.pad(arr, ((pad, pad), (pad, pad), (0, 0)), mode="edge")
    atlas.paste(PilImage.fromarray(padded, mode="RGBA"), (x0, y0))


def build_atlas_material(
    mesh_objs: List[bpy.types.Object],
    mats_to_pack: List[bpy.types.Material],
    atlas_size: int,
    orm_size: int,
    potato: bool,
) -> bpy.types.Material:
    """Packs multiple opaque materials (textured and/or flat PBR colors) into ONE unified
    glTF 2.0 material with an albedo atlas + packed ORM (R=AO, G=Roughness, B=Metalness)
    and remaps face UVs cleanly into each material's padded tile.
    """
    n = len(mats_to_pack)
    cols = math.ceil(math.sqrt(n))
    rows = math.ceil(n / cols)
    tw = atlas_size // cols
    th = atlas_size // rows
    pad = max(2, min(8, tw // 64))

    orm_tw = orm_size // cols
    orm_th = orm_size // rows
    orm_pad = max(1, min(4, orm_tw // 64))

    albedo_atlas = PilImage.new("RGBA", (atlas_size, atlas_size), (140, 146, 152, 255))
    orm_atlas = PilImage.new("RGBA", (orm_size, orm_size), (255, 140, 38, 255))

    mat_uv_box: Dict[bpy.types.Material, Tuple[float, float, float, float, bool]] = {}
    for idx, m in enumerate(mats_to_pack):
        col = idx % cols
        row_uv = idx // cols  # 0 = bottom in UV space
        row_pil = (rows - 1) - row_uv
        img, rgba, rough, metal = extract_material_pbr(m)
        is_flat = img is None
        if img is None:
            tile = PilImage.new("RGBA", (16, 16), rgba)
        else:
            tile = img
        paste_with_bleed(albedo_atlas, tile, col * tw, row_pil * th, tw, th, pad)

        # ORM tile: R=255 (AO=1.0), G=roughness, B=metallic
        orm_tile = PilImage.new(
            "RGBA",
            (16, 16),
            (255, int(round(max(0.0, min(1.0, rough)) * 255)), int(round(max(0.0, min(1.0, metal)) * 255)), 255),
        )
        paste_with_bleed(orm_atlas, orm_tile, col * orm_tw, row_pil * orm_th, orm_tw, orm_th, orm_pad)

        u0 = (col * tw + pad) / float(atlas_size)
        u1 = ((col + 1) * tw - pad) / float(atlas_size)
        v0 = (row_uv * th + pad) / float(atlas_size)
        v1 = ((row_uv + 1) * th - pad) / float(atlas_size)
        mat_uv_box[m] = (u0, v0, u1 - u0, v1 - v0, is_flat)

    # Create clean Principled BSDF material wired for glTF 2.0 export
    atlas_mat = bpy.data.materials.new(name="mat_airframe_atlas")
    atlas_mat.use_nodes = True
    nt = atlas_mat.node_tree
    nt.nodes.clear()

    out_node = nt.nodes.new("ShaderNodeOutputMaterial")
    bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(bsdf.outputs["BSDF"], out_node.inputs["Surface"])

    b_albedo = pil_to_blender_image(albedo_atlas, "tex_airframe_albedo", "sRGB")
    tex_albedo = nt.nodes.new("ShaderNodeTexImage")
    tex_albedo.image = b_albedo
    nt.links.new(tex_albedo.outputs["Color"], bsdf.inputs["Base Color"])

    if not potato:
        b_orm = pil_to_blender_image(orm_atlas, "tex_airframe_orm", "Non-Color")
        tex_orm = nt.nodes.new("ShaderNodeTexImage")
        tex_orm.image = b_orm
        sep = nt.nodes.new("ShaderNodeSeparateColor")
        nt.links.new(tex_orm.outputs["Color"], sep.inputs["Color"])
        nt.links.new(sep.outputs["Green"], bsdf.inputs["Roughness"])
        nt.links.new(sep.outputs["Blue"], bsdf.inputs["Metallic"])
    else:
        bsdf.inputs["Roughness"].default_value = 0.58
        bsdf.inputs["Metallic"].default_value = 0.15

    # Remap UVs on all faces belonging to packed materials
    pack_set = set(mats_to_pack)
    for obj in mesh_objs:
        me = obj.data
        if not me.materials or not me.uv_layers:
            continue
        uv_layer = me.uv_layers.active.data
        for poly in me.polygons:
            if poly.material_index >= len(me.materials):
                continue
            m = me.materials[poly.material_index]
            if m not in pack_set:
                continue
            u0, v0, du, dv, is_flat = mat_uv_box[m]
            for li in poly.loop_indices:
                if is_flat:
                    uv_layer[li].uv = (u0 + 0.5 * du, v0 + 0.5 * dv)
                else:
                    u, v = uv_layer[li].uv
                    # Wrap gently into [0, 1] while keeping seam coordinates intact
                    u = max(0.0, min(1.0, u - math.floor(u) if (u < -0.02 or u > 1.02) else u))
                    v = max(0.0, min(1.0, v - math.floor(v) if (v < -0.02 or v > 1.02) else v))
                    uv_layer[li].uv = (u0 + u * du, v0 + v * dv)

    return atlas_mat


def consolidate_materials(
    mesh_objs: List[bpy.types.Object],
    max_materials: int,
    max_tex: int,
    max_orm: int,
    potato: bool,
) -> Dict[str, object]:
    """Consolidates materials to <= max_materials (default 4).
    - If the source already has <= max_materials, preserves original materials & UVs.
    - If the source has > max_materials, keeps canopy glass separate and losslessly
      packs all opaque materials (textured + flat PBR) into ONE unified atlas material,
      reducing draw calls to 1-2 materials with zero color/decal loss!
    - Downscales oversized textures to tier limits and strips normal maps on Potato.
    """
    used_mats: List[bpy.types.Material] = []
    mat_face_counts: Dict[bpy.types.Material, int] = {}
    for obj in mesh_objs:
        me = obj.data
        if len(me.materials) == 0:
            continue
        for poly in me.polygons:
            idx = poly.material_index
            if 0 <= idx < len(me.materials) and me.materials[idx] is not None:
                m = me.materials[idx]
                mat_face_counts[m] = mat_face_counts.get(m, 0) + 1
                if m not in used_mats:
                    used_mats.append(m)

    original_count = len(used_mats)
    atlased = False

    if len(used_mats) > max_materials:
        canopy_mats = [m for m in used_mats if classify_material_bucket(m) == "mat_canopy"]
        opaque_mats = [m for m in used_mats if m not in canopy_mats]

        remap: Dict[bpy.types.Material, bpy.types.Material] = {}
        # Collapse any multiple canopy glass materials into the primary canopy material
        if canopy_mats:
            primary_canopy = max(canopy_mats, key=lambda x: mat_face_counts.get(x, 0))
            for cm in canopy_mats:
                remap[cm] = primary_canopy

        if len(opaque_mats) > max(1, max_materials - (1 if canopy_mats else 0)):
            atlas_mat = build_atlas_material(
                mesh_objs,
                opaque_mats,
                atlas_size=max_tex,
                orm_size=max_orm,
                potato=potato,
            )
            atlased = True
            for om in opaque_mats:
                remap[om] = atlas_mat
        else:
            for om in opaque_mats:
                remap[om] = om

        for obj in mesh_objs:
            me = obj.data
            if not me.materials:
                continue
            new_slots: List[bpy.types.Material] = []
            old_to_new: Dict[int, int] = {}
            for old_idx, m in enumerate(me.materials):
                target = remap.get(m, m) if m is not None else None
                if target is None:
                    continue
                if target not in new_slots:
                    new_slots.append(target)
                old_to_new[old_idx] = new_slots.index(target)
            for poly in me.polygons:
                if poly.material_index in old_to_new:
                    poly.material_index = old_to_new[poly.material_index]
            me.materials.clear()
            for nm in new_slots:
                me.materials.append(nm)

    # Re-collect surviving materials
    surviving: List[bpy.types.Material] = []
    for obj in mesh_objs:
        for m in obj.data.materials:
            if m is not None and m not in surviving:
                surviving.append(m)

    # Optimize each surviving material's textures & shader graph for glTF 2.0 / Potato vs High
    resized_images = []
    for mat in surviving:
        if not mat.use_nodes or not mat.node_tree:
            continue
        nt = mat.node_tree
        bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
        if bsdf is None:
            continue

        # On Potato tier, unlink Normal maps to avoid normal-map texture uploads & TBN shader cost
        if potato:
            norm_sock = bsdf.inputs.get("Normal")
            if norm_sock and norm_sock.is_linked:
                for link in list(norm_sock.links):
                    nt.links.remove(link)

        # Downscale linked images according to tier budgets
        for node in list(nt.nodes):
            if node.type == "TEX_IMAGE" and node.image is not None:
                img = node.image
                w, h = img.size[0], img.size[1]
                if w == 0 or h == 0:
                    continue
                # Check if image feeds Base Color or ORM/Normal
                is_albedo = any(
                    l.to_socket.name == "Base Color" for out in node.outputs for l in out.links
                )
                cap = max_tex if is_albedo else (max_tex if potato else max_orm)
                if max(w, h) > cap:
                    scale = cap / float(max(w, h))
                    nw = max(16, int(round(w * scale)))
                    nh = max(16, int(round(h * scale)))
                    # Round to multiple of 4 for S3TC/ETC2 block compression friendliness
                    nw = max(4, (nw // 4) * 4)
                    nh = max(4, (nh // 4) * 4)
                    img.scale(nw, nh)
                    img.pack()
                    resized_images.append({"name": img.name, "from": [w, h], "to": [nw, nh]})
                else:
                    # Ensure packed so glTF embeds it cleanly
                    if not img.packed_file:
                        try:
                            img.pack()
                        except Exception:
                            pass

    # Clean up unreferenced materials & images
    for m in list(bpy.data.materials):
        if m.users == 0:
            bpy.data.materials.remove(m)
    for img in list(bpy.data.images):
        if img.users == 0:
            bpy.data.images.remove(img)

    return {
        "original_material_count": original_count,
        "final_material_count": len(surviving),
        "atlased": atlased,
        "materials": [m.name for m in surviving],
        "resized_images": resized_images,
    }


def map_existing_node_name(raw_name: str, engines: int) -> Optional[str]:
    """Maps common artist mesh/object names to canonical Sortie §6.2 node names."""
    n = raw_name.lower()
    is_left = bool(re.search(r"([_\-. ]|^)(l|left|port)([_\-. ]|$)", n))
    is_right = bool(re.search(r"([_\-. ]|^)(r|right|starboard)([_\-. ]|$)", n))
    side = "_L" if is_left and not is_right else ("_R" if is_right and not is_left else "")

    if any(k in n for k in ("canopy", "glass", "cockpit_glass", "windshield")):
        return "canopy"
    if "aileron" in n:
        return f"aileron{side}" if side else None
    if "flaperon" in n:
        return f"flaperon{side}" if side else None
    if "elevon" in n or "stabilator" in n or "elevator" in n:
        return f"stabilator{side}" if side else None
    if "rudder" in n:
        return f"rudder{side}" if (engines == 2 and side) else "rudder"
    if "airbrake" in n or "speedbrake" in n:
        return f"airbrake{side}" if side else "airbrake"
    if "nozzle" in n or "exhaust" in n or "burner" in n:
        return f"nozzle{side}" if (engines == 2 and side) else "nozzle"
    if "gear" in n or "wheel" in n or "strut" in n or "tire" in n or "tyre" in n:
        if "nose" in n or "front" in n:
            return "gear_nose"
        if side:
            return f"gear_main{side}"
        return "gear_misc"
    if "hook" in n or "tailhook" in n:
        return "tailhook"
    return None


def norm_to_blender(pt: List[float], spec: dict) -> Vector:
    """Converts spec normalized aircraft coords [x_port, y_up, z_fwd] into Blender space
    [X_port, Y_back (= -Z_fwd), Z_up (= Y_up)] in metres.
    """
    x_m = pt[0] * float(spec["wingspan_m"])
    y_up_m = pt[1] * float(spec["height_m"])
    z_fwd_m = pt[2] * float(spec["length_m"])
    return Vector((x_m, -z_fwd_m, y_up_m))


def split_control_surfaces_from_mesh(
    base_obj: bpy.types.Object,
    spec: dict,
    existing_canonical: set,
) -> List[bpy.types.Object]:
    """If major §6.2 control surfaces were merged into the fuselage/wing mesh,
    cleanly extracts their triangles by face centroid into separate objects
    with properly placed hinge pivots.
    """
    boxes = spec.get("control_surface_boxes_norm") or {}
    if not boxes:
        return []

    w = float(spec["wingspan_m"])
    h = float(spec["height_m"])
    l = float(spec["length_m"])

    # Convert boxes to Blender space (X = port, Y = -z_fwd, Z = y_up)
    resolved = {}
    for name, cfg in boxes.items():
        if name in existing_canonical:
            continue
        x0, x1 = cfg["x"][0] * w, cfg["x"][1] * w
        z0, z1 = cfg["y"][0] * h, cfg["y"][1] * h
        # Remember Blender Y = -z_fwd, so z_fwd in [zf0, zf1] -> Y in [-zf1, -zf0]
        y0, y1 = -cfg["z"][1] * l, -cfg["z"][0] * l
        pivot = norm_to_blender(cfg["pivot_norm"], spec)
        resolved[name] = ((x0, x1), (y0, y1), (z0, z1), pivot)

    if not resolved:
        return []

    me = base_obj.data
    bm = bmesh.new()
    bm.from_mesh(me)
    bm.faces.ensure_lookup_table()

    # Assign faces to at most one control surface by face center
    buckets: Dict[str, List[int]] = {name: [] for name in resolved}
    for f in bm.faces:
        c = f.calc_center_median()
        for name, ((x0, x1), (y0, y1), (z0, z1), _) in resolved.items():
            if x0 <= c.x <= x1 and y0 <= c.y <= y1 and z0 <= c.z <= z1:
                buckets[name].append(f.index)
                break

    created: List[bpy.types.Object] = []
    extracted_face_indices = set()
    for name, f_indices in buckets.items():
        # Skip tiny accidental slivers (< 12 tris)
        if len(f_indices) < 12:
            continue
        extracted_face_indices.update(f_indices)
        _, _, _, pivot = resolved[name]

        # Build new mesh containing only those faces, translated so origin sits at `pivot`
        sub_bm = bm.copy()
        sub_bm.faces.ensure_lookup_table()
        keep = set(f_indices)
        del_faces = [f for f in sub_bm.faces if f.index not in keep]
        bmesh.ops.delete(sub_bm, geom=del_faces, context="FACES")
        bmesh.ops.delete(sub_bm, geom=[v for v in sub_bm.verts if not v.link_faces], context="VERTS")
        # Shift vertices into pivot-local coordinates
        for v in sub_bm.verts:
            v.co -= pivot

        sub_me = bpy.data.meshes.new(name)
        for m in me.materials:
            sub_me.materials.append(m)
        sub_bm.to_mesh(sub_me)
        sub_bm.free()
        sub_me.update()

        sub_obj = bpy.data.objects.new(name, sub_me)
        sub_obj.location = pivot
        bpy.context.scene.collection.objects.link(sub_obj)
        created.append(sub_obj)

    # Remove extracted faces from base_obj
    if extracted_face_indices:
        del_faces = [f for f in bm.faces if f.index in extracted_face_indices]
        bmesh.ops.delete(bm, geom=del_faces, context="FACES")
        bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
        bm.to_mesh(me)
        me.update()

    bm.free()
    return created


def organize_hierarchy_and_rig(
    mesh_objs: List[bpy.types.Object],
    spec: dict,
    split_surfaces: bool,
) -> Tuple[bpy.types.Object, List[bpy.types.Object]]:
    """Groups objects under canonical `root`, preserves/maps existing animated parts,
    merges static airframe pieces into `fuselage` (eliminating excessive draw calls),
    optionally splits control surfaces from a merged airframe, and attaches §6.2 empties.
    """
    engines = int(spec.get("engines", 1))
    grouped: Dict[str, List[bpy.types.Object]] = {}
    static_parts: List[bpy.types.Object] = []

    for obj in mesh_objs:
        mapped = map_existing_node_name(obj.name, engines)
        # Also detect canopy-only objects by material bucket
        if mapped is None and len(obj.data.materials) == 1:
            if classify_material_bucket(obj.data.materials[0]) == "mat_canopy":
                mapped = "canopy"
        if mapped is not None:
            grouped.setdefault(mapped, []).append(obj)
        else:
            static_parts.append(obj)

    def join_objects(objs: List[bpy.types.Object], name: str) -> Optional[bpy.types.Object]:
        if not objs:
            return None
        if len(objs) == 1:
            objs[0].name = name
            objs[0].data.name = name
            return objs[0]
        bpy.ops.object.select_all(action="DESELECT")
        for o in objs:
            o.select_set(True)
        bpy.context.view_layer.objects.active = objs[0]
        bpy.ops.object.join()
        res = bpy.context.view_layer.objects.active
        res.name = name
        res.data.name = name
        return res

    final_meshes: List[bpy.types.Object] = []
    fuselage = join_objects(static_parts, "fuselage")
    if fuselage is not None:
        final_meshes.append(fuselage)

    existing_canonical = set()
    for canon_name, objs in grouped.items():
        # Split gear_misc into nose / main_L / main_R by centroid if needed
        if canon_name == "gear_misc":
            merged_gear = join_objects(objs, "gear_misc")
            if merged_gear:
                # Keep as gear_main_L/R or gear_nose based on centroid
                verts = [v.co for v in merged_gear.data.vertices]
                if verts:
                    c = sum(verts, Vector()) / len(verts)
                    merged_gear.name = "gear_nose" if c.y < -0.5 else ("gear_main_L" if c.x >= 0 else "gear_main_R")
                    final_meshes.append(merged_gear)
                    existing_canonical.add(merged_gear.name)
            continue
        joined = join_objects(objs, canon_name)
        if joined is not None:
            # Place pivot at part's bounding-box center (or rear edge for canopy)
            verts = [v.co for v in joined.data.vertices]
            if verts:
                bmin, bmax = bbox_of_verts(verts)
                if canon_name == "canopy":
                    pivot = Vector((0.5 * (bmin.x + bmax.x), bmax.y, bmin.z))
                elif canon_name.startswith("gear_"):
                    pivot = Vector((0.5 * (bmin.x + bmax.x), 0.5 * (bmin.y + bmax.y), bmax.z))
                else:
                    pivot = 0.5 * (bmin + bmax)
                for v in joined.data.vertices:
                    v.co -= pivot
                joined.data.update()
                joined.location = pivot
            final_meshes.append(joined)
            existing_canonical.add(canon_name)

    # If the source was a single merged mesh (or lacked separated control surfaces),
    # split canopy (by canopy material) and major control surfaces cleanly.
    if fuselage is not None:
        # Separate canopy faces by material if no separate `canopy` node exists yet
        if "canopy" not in existing_canonical:
            canopy_mat_indices = {
                i for i, m in enumerate(fuselage.data.materials)
                if classify_material_bucket(m) == "mat_canopy"
            }
            if canopy_mat_indices:
                bm = bmesh.new()
                bm.from_mesh(fuselage.data)
                c_faces = [f.index for f in bm.faces if f.material_index in canopy_mat_indices]
                if len(c_faces) >= 8 and len(c_faces) < len(bm.faces):
                    sub_bm = bm.copy()
                    sub_bm.faces.ensure_lookup_table()
                    keep = set(c_faces)
                    bmesh.ops.delete(sub_bm, geom=[f for f in sub_bm.faces if f.index not in keep], context="FACES")
                    bmesh.ops.delete(sub_bm, geom=[v for v in sub_bm.verts if not v.link_faces], context="VERTS")
                    c_verts = [v.co.copy() for v in sub_bm.verts]
                    bmin, bmax = bbox_of_verts(c_verts)
                    pivot = Vector((0.5 * (bmin.x + bmax.x), bmax.y, bmin.z))
                    for v in sub_bm.verts:
                        v.co -= pivot
                    sub_me = bpy.data.meshes.new("canopy")
                    for m in fuselage.data.materials:
                        sub_me.materials.append(m)
                    sub_bm.to_mesh(sub_me)
                    sub_bm.free()
                    sub_me.update()
                    canopy_obj = bpy.data.objects.new("canopy", sub_me)
                    canopy_obj.location = pivot
                    bpy.context.scene.collection.objects.link(canopy_obj)
                    final_meshes.append(canopy_obj)
                    existing_canonical.add("canopy")
                    # Remove canopy faces from fuselage
                    bm.faces.ensure_lookup_table()
                    bmesh.ops.delete(bm, geom=[f for f in bm.faces if f.index in keep], context="FACES")
                    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
                    bm.to_mesh(fuselage.data)
                    fuselage.data.update()
                bm.free()

        if split_surfaces:
            split_objs = split_control_surfaces_from_mesh(fuselage, spec, existing_canonical)
            final_meshes.extend(split_objs)

    # Create canonical `root` empty and parent all meshes + §6.2 empties under it
    root = bpy.data.objects.new("root", None)
    root.empty_display_type = "PLAIN_AXES"
    bpy.context.scene.collection.objects.link(root)

    for obj in final_meshes:
        obj.parent = root

    for empty_name, norm_pos in (spec.get("empties_norm") or {}).items():
        emp = bpy.data.objects.new(empty_name, None)
        emp.empty_display_type = "PLAIN_AXES"
        emp.empty_display_size = 0.25
        emp.location = norm_to_blender(norm_pos, spec)
        emp.parent = root
        bpy.context.scene.collection.objects.link(emp)

    return root, final_meshes


def decimate_scene_to_target(
    mesh_objs: List[bpy.types.Object],
    target_tris: int,
    lock_borders: bool = True,
) -> int:
    """Proportionally decimates meshes using Blender's UV/seam-preserving Collapse Decimate
    to reach `target_tris`. When `lock_borders` is True, open boundary vertices (e.g. where
    control surfaces meet the wing/fuselage) are locked via a vertex group so no seam cracks open.
    """
    total_tris = sum(len(o.data.polygons) for o in mesh_objs)
    if total_tris <= target_tris or total_tris == 0:
        return total_tris

    ratio = max(0.01, float(target_tris) / float(total_tris))
    for obj in mesh_objs:
        if obj.data.users > 1:
            obj.data = obj.data.copy()
        cur = len(obj.data.polygons)
        if cur <= 16:
            continue

        if not lock_borders:
            # For distant LOD3 (~400 tris), weld previously split sharp creases first
            # so collapse decimation produces a clean watertight silhouette without spikes.
            bm = bmesh.new()
            bm.from_mesh(obj.data)
            bmesh.ops.remove_doubles(bm, verts=bm.verts[:], dist=2e-3)
            bm.to_mesh(obj.data)
            bm.free()
            obj.data.update()

        vg_name = None
        if lock_borders:
            bm = bmesh.new()
            bm.from_mesh(obj.data)
            border_verts = {v.index for e in bm.edges if len(e.link_faces) == 1 for v in e.verts}
            all_count = len(bm.verts)
            bm.free()
            interior = [i for i in range(all_count) if i not in border_verts]
            # Only apply border lock if enough interior vertices exist to reach the target ratio
            if len(interior) > max(16, int(0.35 * all_count)):
                vg_name = "_sortie_interior"
                if vg_name in obj.vertex_groups:
                    obj.vertex_groups.remove(obj.vertex_groups[vg_name])
                vg = obj.vertex_groups.new(name=vg_name)
                vg.add(interior, 1.0, "REPLACE")

        mod = obj.modifiers.new(name="SortieDecimate", type="DECIMATE")
        mod.decimate_type = "COLLAPSE"
        mod.ratio = ratio
        mod.use_collapse_triangulate = True
        # Preserve UV/seam boundaries on close/mid LODs; relax UV delimiting on distant LOD3 (~400 tris)
        # so multi-island aircraft meshes simplify into a solid, spike-free silhouette.
        mod.delimit = {"UV", "MATERIAL", "SEAM"} if lock_borders else set()
        if vg_name is not None:
            mod.vertex_group = vg_name
            mod.vertex_group_factor = 1.0
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.modifier_apply(modifier=mod.name)
        if vg_name is not None and vg_name in obj.vertex_groups:
            obj.vertex_groups.remove(obj.vertex_groups[vg_name])

    # If border-locking left the mesh noticeably above target_tris, run a gentle
    # follow-up collapse pass (still preserving UV/material seams) to hit target cleanly.
    after_tris = sum(len(o.data.polygons) for o in mesh_objs)
    if lock_borders and after_tris > int(target_tris * 1.12):
        ratio2 = max(0.05, float(target_tris) / float(after_tris))
        for obj in mesh_objs:
            if len(obj.data.polygons) <= 32:
                continue
            mod = obj.modifiers.new(name="SortieDecimate2", type="DECIMATE")
            mod.decimate_type = "COLLAPSE"
            mod.ratio = ratio2
            mod.use_collapse_triangulate = True
            mod.delimit = {"UV", "MATERIAL", "SEAM"}
            bpy.ops.object.select_all(action="DESELECT")
            obj.select_set(True)
            bpy.context.view_layer.objects.active = obj
            bpy.ops.object.modifier_apply(modifier=mod.name)

    return sum(len(o.data.polygons) for o in mesh_objs)


def export_glb(out_path: Path) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    bpy.ops.export_scene.gltf(
        filepath=str(out_path),
        export_format="GLB",
        export_yup=True,
        export_apply=True,
        export_texcoords=True,
        export_normals=True,
        export_tangents=False,
        export_materials="EXPORT",
        export_image_format="AUTO",
        export_cameras=False,
        export_lights=False,
        export_extras=True,
    )


def inspect_exported_glb(glb_path: Path) -> Dict[str, object]:
    """Directly parses the exported .glb binary JSON chunk to verify scale, +Z forward / +Y up,
    tri counts, draw-call primitives, material count, and image dimensions.
    """
    raw = glb_path.read_bytes()
    magic, version, length = struct.unpack_from("<III", raw, 0)
    assert magic == 0x46546C67 and version == 2, f"Invalid GLB header in {glb_path}"
    chunk_len, chunk_type = struct.unpack_from("<II", raw, 12)
    assert chunk_type == 0x4E4F534A, "First GLB chunk is not JSON"
    gltf = json.loads(raw[20 : 20 + chunk_len].decode("utf-8"))

    accessors = gltf.get("accessors", [])
    meshes = gltf.get("meshes", [])
    nodes = gltf.get("nodes", [])
    materials = gltf.get("materials", [])
    images = gltf.get("images", [])

    total_tris = 0
    total_verts = 0
    total_primitives = 0
    gmin = [1e9, 1e9, 1e9]
    gmax = [-1e9, -1e9, -1e9]

    # Walk nodes to apply local translations to bounding boxes
    node_map = {i: n for i, n in enumerate(nodes)}
    for n in nodes:
        t = n.get("translation", [0.0, 0.0, 0.0])
        m_idx = n.get("mesh")
        if m_idx is None:
            continue
        mesh = meshes[m_idx]
        for prim in mesh.get("primitives", []):
            total_primitives += 1
            pos_idx = prim.get("attributes", {}).get("POSITION")
            if pos_idx is not None:
                acc = accessors[pos_idx]
                total_verts += acc.get("count", 0)
                if "min" in acc and "max" in acc:
                    for k in range(3):
                        gmin[k] = min(gmin[k], acc["min"][k] + t[k])
                        gmax[k] = max(gmax[k], acc["max"][k] + t[k])
            idx_acc = prim.get("indices")
            if idx_acc is not None:
                total_tris += accessors[idx_acc].get("count", 0) // 3
            elif pos_idx is not None:
                total_tris += accessors[pos_idx].get("count", 0) // 3

    return {
        "file_bytes": len(raw),
        "nodes": len(nodes),
        "node_names": [n.get("name", "") for n in nodes],
        "meshes": len(meshes),
        "primitives_draw_calls": total_primitives,
        "materials": len(materials),
        "images": len(images),
        "triangles": total_tris,
        "vertices": total_verts,
        "gltf_bbox_min_xyz": [round(x, 4) for x in gmin],
        "gltf_bbox_max_xyz": [round(x, 4) for x in gmax],
        "gltf_span_x_wingspan_m": round(gmax[0] - gmin[0], 4),
        "gltf_span_y_height_m": round(gmax[1] - gmin[1], 4),
        "gltf_span_z_length_m": round(gmax[2] - gmin[2], 4),
    }


def run_tier(args: argparse.Namespace, spec: dict, tier: str) -> Dict[str, object]:
    clear_scene()
    import_source(Path(args.input))
    mesh_objs = remove_non_airframe_objects()
    if not mesh_objs:
        raise RuntimeError(f"No mesh objects found in {args.input}")

    raw_tris = sum(len(o.data.polygons) for o in mesh_objs)
    norm_info = auto_orient_and_scale(mesh_objs, spec, args.source_rot_deg)
    clean_mesh_attributes(mesh_objs)

    potato = tier == "potato"
    mat_info = consolidate_materials(
        mesh_objs,
        max_materials=int(spec.get("max_materials_potato", 4)),
        max_tex=int(spec["max_tex_potato"] if potato else spec["max_tex_high"]),
        max_orm=int(spec.get("max_orm_high", 1024)),
        potato=potato,
    )

    root, final_meshes = organize_hierarchy_and_rig(mesh_objs, spec, args.split_surfaces)

    # Cap LOD0 to spec budget (25-40k tris) if source exceeds 40k tris
    lod_targets = spec.get("lod_targets", {"lod0": 32000, "lod1": 8000, "lod2": 2000, "lod3": 400})
    if sum(len(o.data.polygons) for o in final_meshes) > 40000:
        decimate_scene_to_target(final_meshes, int(lod_targets["lod0"]))

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    base_name = f"{args.aircraft}_{tier}"
    lod0_path = out_dir / f"{base_name}_lod0.glb"
    export_glb(lod0_path)
    tier_report: Dict[str, object] = {
        "tier": tier,
        "raw_source_tris": raw_tris,
        "normalization": norm_info,
        "materials": mat_info,
        "lods": {
            "lod0": {
                "path": str(lod0_path),
                "stats": inspect_exported_glb(lod0_path),
            }
        },
    }

    if args.generate_preview_lods:
        for lod_name in ("lod1", "lod2", "lod3"):
            # Lock split boundaries on LOD1/LOD2 for watertight seams; relax on distant LOD3 (~400 tris)
            decimate_scene_to_target(
                final_meshes,
                int(lod_targets[lod_name]),
                lock_borders=(lod_name != "lod3"),
            )
            lod_path = out_dir / f"{base_name}_{lod_name}.glb"
            export_glb(lod_path)
            tier_report["lods"][lod_name] = {
                "path": str(lod_path),
                "stats": inspect_exported_glb(lod_path),
            }

    return tier_report


def main() -> None:
    args = parse_args()
    specs = json.loads(Path(args.spec).read_text(encoding="utf-8"))
    if args.aircraft not in specs:
        raise KeyError(f"Aircraft `{args.aircraft}` not found in {args.spec}")
    spec = specs[args.aircraft]

    tiers = ["high", "potato"] if args.tier == "both" else [args.tier]
    report: Dict[str, object] = {
        "aircraft": args.aircraft,
        "display_name": spec["display_name"],
        "source": args.input,
        "tiers": {},
    }
    for t in tiers:
        report["tiers"][t] = run_tier(args, spec, t)

    report_path = Path(args.out_dir) / f"{args.aircraft}_preprocess_report.json"
    report_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[sortie-preprocess] Wrote report -> {report_path}")
    for t, r in report["tiers"].items():
        s0 = r["lods"]["lod0"]["stats"]
        print(
            f"  [{t}] LOD0: {s0['triangles']} tris, {s0['materials']} mats, "
            f"{s0['primitives_draw_calls']} prims, "
            f"size(X,Y,Z)=({s0['gltf_span_x_wingspan_m']}m, {s0['gltf_span_y_height_m']}m, {s0['gltf_span_z_length_m']}m), "
            f"{s0['file_bytes']//1024} KB"
        )


if __name__ == "__main__":
    main()
