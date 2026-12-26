#!/usr/bin/env python3
"""Standalone GLB validator & Potato-budget checker for Sortie aircraft assets
(PLAN.md §5.2, §6.1-6.3, docs/decisions.md D-052).

Checks:
  - glTF 2.0 binary validity & stripped vertex attributes
  - Canonical orientation (+Z forward / +Y up), real-world metre scale, CG origin
  - §6.2 node hierarchy & required empties
  - Material / draw-call caps (<= 4 materials per aircraft on Potato)
  - Texture dimensions (<= 1024^2 Potato, <= 2048^2 High) & VRAM footprint
  - Multi-LOD triangle targets & 16-aircraft Potato scene budget
"""

from __future__ import annotations

import argparse
import io
import json
import struct
import sys
from pathlib import Path
from typing import Dict, List, Tuple

from PIL import Image


ALLOWED_ATTRS_POTATO = {"POSITION", "NORMAL", "TEXCOORD_0"}
ALLOWED_ATTRS_HIGH = {"POSITION", "NORMAL", "TEXCOORD_0", "TANGENT"}

LOD_MAX_TRIS = {
    "lod0": 40_000,
    "lod1": 10_000,
    "lod2": 2_500,
    "lod3": 600,
}

REQUIRED_EMPTIES = [
    "cg",
    "eye_point_cockpit",
    "nozzle_center_0",
    "contrail_L",
    "contrail_R",
    "gun_muzzle_0",
    "wheel_contact_nose",
    "wheel_contact_main_L",
    "wheel_contact_main_R",
    "countermeasure_dispenser",
]


def parse_glb(path: Path) -> Tuple[dict, bytes]:
    raw = path.read_bytes()
    if len(raw) < 20:
        raise ValueError(f"{path}: file too small")
    magic, version, total_len = struct.unpack_from("<III", raw, 0)
    if magic != 0x46546C67 or version != 2:
        raise ValueError(f"{path}: invalid glTF 2.0 magic/version")
    json_len, json_type = struct.unpack_from("<II", raw, 12)
    if json_type != 0x4E4F534A:
        raise ValueError(f"{path}: missing JSON chunk")
    gltf = json.loads(raw[20 : 20 + json_len].decode("utf-8"))

    bin_offset = 20 + json_len
    bin_data = b""
    if bin_offset + 8 <= len(raw):
        bin_len, bin_type = struct.unpack_from("<II", raw, bin_offset)
        if bin_type == 0x004E4942:
            bin_data = raw[bin_offset + 8 : bin_offset + 8 + bin_len]
    return gltf, bin_data


def inspect_images(gltf: dict, bin_data: bytes) -> List[dict]:
    views = gltf.get("bufferViews", [])
    results = []
    for idx, img in enumerate(gltf.get("images", [])):
        bv_idx = img.get("bufferView")
        if bv_idx is None:
            continue
        bv = views[bv_idx]
        off = bv.get("byteOffset", 0)
        ln = bv["byteLength"]
        blob = bin_data[off : off + ln]
        with Image.open(io.BytesIO(blob)) as im:
            w, h = im.size
            mode = im.mode
        # Uncompressed RGBA8 + full mip chain (~1.333x)
        vram_rgba_bytes = int(w * h * 4 * (4.0 / 3.0))
        # S3TC/ETC2 BC1/BC3 average (~0.75 B/px + mip chain)
        vram_bc_bytes = int(w * h * 1.0 * (4.0 / 3.0))
        results.append({
            "index": idx,
            "name": img.get("name", f"image_{idx}"),
            "mime": img.get("mimeType", ""),
            "width": w,
            "height": h,
            "mode": mode,
            "encoded_bytes": ln,
            "vram_rgba_kb": round(vram_rgba_bytes / 1024.0, 1),
            "vram_compressed_kb": round(vram_bc_bytes / 1024.0, 1),
        })
    return results


def validate_glb(path: Path, spec: dict, tier: str, lod: str) -> Tuple[List[str], List[str], dict]:
    errors: List[str] = []
    warnings: List[str] = []
    gltf, bin_data = parse_glb(path)

    accessors = gltf.get("accessors", [])
    meshes = gltf.get("meshes", [])
    nodes = gltf.get("nodes", [])
    materials = gltf.get("materials", [])
    node_names = {n.get("name", "") for n in nodes}

    # Hierarchy & empties check
    if "root" not in node_names:
        errors.append("Missing canonical `root` node")
    if "fuselage" not in node_names:
        errors.append("Missing `fuselage` mesh node")
    for req in REQUIRED_EMPTIES:
        if req not in node_names:
            errors.append(f"Missing required §6.2 empty `{req}`")
    if not any(n.startswith("afterburner_plume") for n in node_names):
        errors.append("Missing `afterburner_plume*` empty")
    if not any(n.startswith("hardpoint_") for n in node_names):
        errors.append("Missing `hardpoint_*` empties")

    # Attributes, triangle counts, bounds
    allowed_attrs = ALLOWED_ATTRS_POTATO if tier == "potato" else ALLOWED_ATTRS_HIGH
    total_tris = 0
    total_verts = 0
    total_prims = 0
    gmin = [1e9, 1e9, 1e9]
    gmax = [-1e9, -1e9, -1e9]
    extra_attrs = set()

    for n in nodes:
        t = n.get("translation", [0.0, 0.0, 0.0])
        m_idx = n.get("mesh")
        if m_idx is None:
            continue
        for prim in meshes[m_idx].get("primitives", []):
            total_prims += 1
            attrs = prim.get("attributes", {})
            for a in attrs:
                if a not in allowed_attrs:
                    extra_attrs.add(a)
            pos_idx = attrs.get("POSITION")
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

    if extra_attrs:
        errors.append(f"Unused/disallowed vertex attributes present: {sorted(extra_attrs)}")

    # Scale & orientation check (+Z length, +X span, +Y height)
    span_x = gmax[0] - gmin[0]
    span_y = gmax[1] - gmin[1]
    span_z = gmax[2] - gmin[2]
    exp_len = float(spec["length_m"])
    if abs(span_z - exp_len) / exp_len > 0.05:
        errors.append(f"+Z length {span_z:.2f}m deviates >5% from spec {exp_len:.2f}m")
    if span_z <= span_x or span_x <= span_y:
        warnings.append(
            f"Unusual aspect ratio span(X={span_x:.2f}, Y={span_y:.2f}, Z={span_z:.2f}) — check orientation"
        )
    if abs(0.5 * (gmin[0] + gmax[0])) > 0.25:
        errors.append(f"Airframe not centered on X=0 (mid_x={0.5*(gmin[0]+gmax[0]):.3f}m)")
    if not (gmin[2] < 0.0 < gmax[2]):
        errors.append(f"Origin CG not inside longitudinal Z span [{gmin[2]:.2f}, {gmax[2]:.2f}]")

    # Material & draw-call check
    max_mats = int(spec.get("max_materials_potato", 4))
    if tier == "potato" and len(materials) > max_mats:
        errors.append(f"Potato material count {len(materials)} exceeds limit {max_mats}")

    # Triangle budget check
    max_tris = LOD_MAX_TRIS.get(lod, 40_000)
    if total_tris > max_tris:
        errors.append(f"{lod} triangles {total_tris} exceeds budget {max_tris}")

    # Texture size & VRAM check
    images = inspect_images(gltf, bin_data)
    max_tex = int(spec["max_tex_potato"] if tier == "potato" else spec["max_tex_high"])
    total_vram_rgba_mb = sum(im["vram_rgba_kb"] for im in images) / 1024.0
    total_vram_bc_mb = sum(im["vram_compressed_kb"] for im in images) / 1024.0
    for im in images:
        if max(im["width"], im["height"]) > max_tex:
            errors.append(
                f"Image `{im['name']}` ({im['width']}x{im['height']}) exceeds {tier} cap {max_tex}px"
            )

    summary = {
        "file": str(path),
        "tier": tier,
        "lod": lod,
        "triangles": total_tris,
        "vertices": total_verts,
        "materials": len(materials),
        "draw_calls_primitives": total_prims,
        "length_z_m": round(span_z, 3),
        "wingspan_x_m": round(span_x, 3),
        "height_y_m": round(span_y, 3),
        "images": images,
        "vram_rgba_mb": round(total_vram_rgba_mb, 2),
        "vram_compressed_mb": round(total_vram_bc_mb, 2),
        "errors": errors,
        "warnings": warnings,
    }
    return errors, warnings, summary


REQUIRED_COCKPIT_NODES = [
    "cockpit_root",
    "cockpit_tub",
    "stick",
    "throttle",
    "pedals",
    "canopy",
    "hud_combiner",
    "mfd_L",
    "mfd_R",
    "ded",
    "eye_point_cockpit",
]


def validate_cockpit_glb(path: Path, tier: str) -> Tuple[List[str], List[str], dict]:
    errors: List[str] = []
    warnings: List[str] = []
    gltf, bin_data = parse_glb(path)
    accessors = gltf.get("accessors", [])
    meshes = gltf.get("meshes", [])
    nodes = gltf.get("nodes", [])
    materials = gltf.get("materials", [])
    node_names = {n.get("name", "") for n in nodes}

    for req in REQUIRED_COCKPIT_NODES:
        if req not in node_names:
            errors.append(f"Missing required cockpit node `{req}`")
    if not {"rwr", "mfd_T"} & set(node_names):
        errors.append("Missing threat display `rwr` or `mfd_T`")

    total_tris = 0
    total_verts = 0
    total_prims = 0
    for n in nodes:
        m_idx = n.get("mesh")
        if m_idx is None:
            continue
        for prim in meshes[m_idx].get("primitives", []):
            total_prims += 1
            pos_idx = prim.get("attributes", {}).get("POSITION")
            if pos_idx is not None:
                total_verts += accessors[pos_idx].get("count", 0)
            idx_acc = prim.get("indices")
            if idx_acc is not None:
                total_tris += accessors[idx_acc].get("count", 0) // 3
            elif pos_idx is not None:
                total_tris += accessors[pos_idx].get("count", 0) // 3

    max_tris = 35_000 if tier == "potato" else 120_000
    if total_tris > max_tris:
        errors.append(f"Cockpit triangles {total_tris} exceeds {max_tris:,} cap")
    if len(materials) > 6:
        errors.append(f"Cockpit material count {len(materials)} exceeds 6-draw-call cap")

    images = inspect_images(gltf, bin_data)
    max_tex = 1024 if tier == "potato" else 2048
    for im in images:
        if max(im["width"], im["height"]) > max_tex:
            errors.append(f"Cockpit image `{im['name']}` ({im['width']}x{im['height']}) exceeds {max_tex}px")
    vram_rgba_mb = sum(im["vram_rgba_kb"] for im in images) / 1024.0
    vram_bc_mb = sum(im["vram_compressed_kb"] for im in images) / 1024.0

    summary = {
        "file": str(path),
        "tier": tier,
        "triangles": total_tris,
        "vertices": total_verts,
        "materials": len(materials),
        "draw_calls_primitives": total_prims,
        "vram_rgba_mb": round(vram_rgba_mb, 2),
        "vram_compressed_mb": round(vram_bc_mb, 2),
        "errors": errors,
        "warnings": warnings,
    }
    return errors, warnings, summary


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("--spec", required=True)
    p.add_argument("--aircraft", required=True)
    p.add_argument("--dir", required=True, help="Prepared directory containing <id>_<tier>_lod*.glb")
    args = p.parse_args()

    specs = json.loads(Path(args.spec).read_text(encoding="utf-8"))
    spec = specs[args.aircraft]
    d = Path(args.dir)

    all_ok = True
    results = []
    for tier in ("high", "potato"):
        for lod in ("lod0", "lod1", "lod2", "lod3"):
            path = d / f"{args.aircraft}_{tier}_{lod}.glb"
            if not path.exists():
                continue
            errs, warns, summary = validate_glb(path, spec, tier, lod)
            results.append(summary)
            status = "PASS" if not errs else "FAIL"
            if errs:
                all_ok = False
            print(
                f"[{status}] {path.name:28} | tris={summary['triangles']:6d} | "
                f"mats={summary['materials']} | prims={summary['draw_calls_primitives']:2d} | "
                f"tex={summary['vram_rgba_mb']:4.1f}MB RGBA ({summary['vram_compressed_mb']:3.1f}MB BC) | "
                f"L={summary['length_z_m']:.2f}m W={summary['wingspan_x_m']:.2f}m H={summary['height_y_m']:.2f}m"
            )
            for w in warns:
                print(f"    WARN: {w}")
            for e in errs:
                print(f"    ERR:  {e}")

    # 16-aircraft Potato formation budget projection (typical combat engagement:
    # 1 player/close LOD0 + 3 wingmen/nearby LOD1 + 6 mid-range LOD2 + 6 distant LOD3)
    pot = {r["lod"]: r for r in results if r["tier"] == "potato"}
    if all(k in pot for k in ("lod0", "lod1", "lod2", "lod3")):
        tris_16 = (
            1 * pot["lod0"]["triangles"]
            + 3 * pot["lod1"]["triangles"]
            + 6 * pot["lod2"]["triangles"]
            + 6 * pot["lod3"]["triangles"]
        )
        # Note: each aircraft instance renders <= materials draw calls once static parts are batched
        draws_16 = 16 * pot["lod0"]["materials"]
        vram_shared = pot["lod0"]["vram_rgba_mb"]
        print(
            f"\n16-aircraft Potato projection (1xLOD0 + 3xLOD1 + 6xLOD2 + 6xLOD3): "
            f"{tris_16:,} tris (budget <= 150,000), "
            f"<= {draws_16} material-batched draws (budget <= 150), "
            f"{vram_shared:.1f} MB shared type textures (budget <= 128 MB)"
        )
        if tris_16 > 150_000 or draws_16 > 150 or vram_shared > 128.0:
            print("  FAIL: 16-aircraft Potato budget exceeded!")
            all_ok = False

    # Also validate cockpit_<tier>.glb if present in the same directory
    for tier in ("high", "potato"):
        cpath = d / f"{args.aircraft}_cockpit_{tier}.glb"
        if not cpath.exists():
            continue
        errs, warns, summary = validate_cockpit_glb(cpath, tier)
        status = "PASS" if not errs else "FAIL"
        if errs:
            all_ok = False
        print(
            f"[{status}] {cpath.name:28} | tris={summary['triangles']:6d} | "
            f"mats={summary['materials']} | prims={summary['draw_calls_primitives']:2d} | "
            f"tex={summary['vram_rgba_mb']:4.1f}MB RGBA ({summary['vram_compressed_mb']:3.1f}MB BC)"
        )
        for w in warns:
            print(f"    WARN: {w}")
        for e in errs:
            print(f"    ERR:  {e}")

    return 0 if all_ok else 1


if __name__ == "__main__":
    sys.exit(main())
