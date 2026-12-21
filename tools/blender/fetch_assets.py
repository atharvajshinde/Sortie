#!/usr/bin/env python3
"""Reproducible downloader & SHA-256 verifier for Sortie's sourced CC-BY 4.0
raw `.glb` assets (logged in `assets/CREDITS.md`).

Usage:
  python3 tools/blender/fetch_assets.py
"""

from __future__ import annotations

import hashlib
import os
import sys
import urllib.request
from pathlib import Path

BASE = "https://huggingface.co/datasets/allenai/objaverse/resolve/main/"

ASSETS = [
    (
        "assets/raw/f16c/source_manilov_f16.glb",
        BASE + "glbs/000-122/4eecf423b8454c2ba2a371a7bfe9f157.glb",
        "5c80d3f9e7088c217c3606965c33fb19b774e099fa1e4792c0462be6123f8868",
        "F16 by manilov.ap (CC-BY 4.0)",
    ),
    (
        "assets/raw/f15c/source_manilov_f15.glb",
        BASE + "glbs/000-099/41f899ab2bef4cc3a1a40929569d5f96.glb",
        "61e4337b227dd00f5ef8083f5238d7be379d58fea3f8c6dd660f0c740b5e7638",
        "F15 by manilov.ap (CC-BY 4.0)",
    ),
    (
        "assets/raw/fa18c/source_manilov_f18.glb",
        BASE + "glbs/000-133/1078f49726f34447ba5ec116b6ee50d0.glb",
        "afd682ce3a01f945bcdbbb29db9e900d597ffd0287ef4e884540cdd0497e06f4",
        "F18 by manilov.ap (CC-BY 4.0)",
    ),
    (
        "assets/raw/shared/ejection_seat_lm.glb",
        BASE + "glbs/000-073/4073d1a99a264958943948318f5d79f3.glb",
        "aa9729a316bd96fe0a55f28ae3b5f4f9dd6c3fa356f8363dc2a65badc80953a9",
        "Ejection Seat by lm9241221 (CC-BY 4.0)",
    ),
    (
        "assets/raw/shared/stick_pquijano.glb",
        BASE + "glbs/000-078/55df0a71f0714e5eaa6ee8e8db52fece.glb",
        "47cf5ade515cade3b4c444c7a08404fa47d13d8e59120f5b6f201127b4496522",
        "Phaze Flight Stick by PQuijano (CC-BY 4.0)",
    ),
    (
        "assets/raw/shared/throttle_fa18.glb",
        BASE + "glbs/000-001/741c3b6d01314ed6b7897d1103d8b15a.glb",
        "6be1abec0064bc8a7124fca84148340adfd10364fb5a367d35f88d7830e65da2",
        "F/A-18 Throttle Grips by RightRudder_LeftStick (CC-BY 4.0)",
    ),
    (
        "assets/raw/shared/avionics_tonywony.glb",
        BASE + "glbs/000-057/c011fbefd6ae4a8a88fbceefd14d57fa.glb",
        "f30f1c47bf6630d5f6678150a5c54b9049f17b3ec24731342376abaee000243b",
        "Aircraft Avionics Pack by TonyWony (CC-BY 4.0)",
    ),
    (
        "assets/raw/shared/weapons_pack.glb",
        BASE + "glbs/000-067/4c231dda5e8a4db39c2f53c3e16f57e9.glb",
        "c8228e91b48383b0f94f08dad91d35ebc17d8d568f268aa8b406bc4424b7cdec",
        "Fighter Weapons Pack by ekmekarasikodlamayan (CC-BY 4.0)",
    ),
]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    root = Path(__file__).resolve().parents[2]
    for rel, url, expected_hash, desc in ASSETS:
        dest = root / rel
        if dest.exists() and sha256(dest) == expected_hash:
            print(f"[OK]  {rel} ({desc})")
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        print(f"[GET] {rel} <- {url}")
        req = urllib.request.Request(url, headers={"User-Agent": "Sortie-Asset-Fetch/1.0"})
        with urllib.request.urlopen(req, timeout=180) as r, dest.open("wb") as out:
            out.write(r.read())
        got = sha256(dest)
        if got != expected_hash:
            print(f"[ERR] SHA-256 mismatch for {rel}: expected {expected_hash}, got {got}", file=sys.stderr)
            return 1
        print(f"[OK]  Verified {rel} ({os.path.getsize(dest)/1024:.1f} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
