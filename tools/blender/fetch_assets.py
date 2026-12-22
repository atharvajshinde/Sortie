#!/usr/bin/env python3
"""Downloads the MakeHuman files (CC0) for the pilot's hands and checks their SHA-256.

Usage:
  python3 tools/blender/fetch_assets.py
"""

from __future__ import annotations

import hashlib
import os
import sys
import urllib.request
from pathlib import Path

MAKEHUMAN = (
    "https://raw.githubusercontent.com/makehumancommunity/makehuman/"
    "a8bc2d54ff0ac92e78ff71431b1023eda42bf482/makehuman/data/"
)

ASSETS = [
    (
        "assets/raw/makehuman/base.obj",
        MAKEHUMAN + "3dobjs/base.obj",
        "8e761e6624b8f54536409135d1636da63b32486a90d4897f84e121d144f6fb4c",
        "MakeHuman base mesh (CC0 1.0), for the pilot's hands",
    ),
    (
        "assets/raw/makehuman/default.mhskel",
        MAKEHUMAN + "rigs/default.mhskel",
        "99f179bce0aa850b45d4191a1d0d234c5851f881c057439470ded3bddf729a24",
        "MakeHuman skeleton (CC0 1.0)",
    ),
    (
        "assets/raw/makehuman/default_weights.mhw",
        MAKEHUMAN + "rigs/default_weights.mhw",
        "0f3641d651ae3d00ad6b4ccee43142edb109d3bd909d27d9e4139ef1beed8625",
        "MakeHuman joint weights (CC0 1.0)",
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
