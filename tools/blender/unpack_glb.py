#!/usr/bin/env python3
"""Unpacks a glTF binary that uses EXT_meshopt_compression, for Blender builds
without the decoder (Arch Linux's has none).

    python3 -I tools/blender/unpack_glb.py IN.glb OUT.glb

Needs g++ and the sources of the `meshopt` crate, which `cargo fetch` gets. The
decoder is built into a temporary folder. Textures and the 16-bit positions of
KHR_mesh_quantization are left as they are: Blender reads both.
"""
import ctypes
import glob
import json
import os
import struct
import subprocess
import sys
import tempfile

MODES = {"ATTRIBUTES": "meshopt_decodeVertexBuffer", "TRIANGLES": "meshopt_decodeIndexBuffer", "INDICES": "meshopt_decodeIndexSequence"}
FILTERS = {"OCTAHEDRAL": "meshopt_decodeFilterOct", "QUATERNION": "meshopt_decodeFilterQuat", "EXPONENTIAL": "meshopt_decodeFilterExp"}


def decoder(folder):
    found = sorted(glob.glob(os.path.expanduser("~/.cargo/registry/src/*/meshopt-*/vendor/src")))
    if not found:
        sys.exit("the meshopt crate is not here: run `cargo fetch` first")
    names = ["vertexcodec", "indexcodec", "vertexfilter", "allocator"]
    files = [os.path.join(found[-1], f"{n}.cpp") for n in names]
    lib = os.path.join(folder, "libmeshopt.so")
    subprocess.run(["g++", "-O2", "-shared", "-fPIC", "-o", lib, *[f for f in files if os.path.exists(f)]], check=True)
    return ctypes.CDLL(lib)


def main(src, dst):
    data = open(src, "rb").read()
    size = struct.unpack("<I", data[12:16])[0]
    doc = json.loads(data[20 : 20 + size])
    blob = data[20 + size + 8 :]
    out = bytearray()
    with tempfile.TemporaryDirectory() as folder:
        lib = decoder(folder)
        for view in doc["bufferViews"]:
            packed = view.get("extensions", {}).pop("EXT_meshopt_compression", None)
            if not view.get("extensions"):
                view.pop("extensions", None)
            if packed:
                count, stride = packed["count"], packed["byteStride"]
                at = packed.get("byteOffset", 0)
                raw = blob[at : at + packed["byteLength"]]
                room = ctypes.create_string_buffer(count * stride)
                size_t = ctypes.c_size_t
                code = getattr(lib, MODES[packed["mode"]])(room, size_t(count), size_t(stride), raw, size_t(len(raw)))
                if code != 0:
                    sys.exit(f"cannot decode a part of {src}: {code}")
                name = packed.get("filter", "NONE")
                if name != "NONE":
                    getattr(lib, FILTERS[name])(room, size_t(count), size_t(stride))
                part = room.raw
            else:
                at = view.get("byteOffset", 0)
                part = blob[at : at + view["byteLength"]]
            out += b"\0" * (-len(out) % 4)
            view.update(buffer=0, byteOffset=len(out), byteLength=len(part))
            out += part
    out += b"\0" * (-len(out) % 4)
    doc["buffers"] = [{"byteLength": len(out)}]
    for key in ("extensionsUsed", "extensionsRequired"):
        kept = [e for e in doc.get(key, []) if e != "EXT_meshopt_compression"]
        doc.pop(key, None)
        if kept:
            doc[key] = kept
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    with open(dst, "wb") as f:
        f.write(struct.pack("<4sII", b"glTF", 2, 12 + 8 + len(text) + 8 + len(out)))
        f.write(struct.pack("<I4s", len(text), b"JSON") + text)
        f.write(struct.pack("<I4s", len(out), b"BIN\0") + out)


if __name__ == "__main__":
    main(*sys.argv[1:])
