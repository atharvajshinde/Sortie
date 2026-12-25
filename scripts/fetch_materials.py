#!/usr/bin/env python3
"""Bakes the ground materials that the terrain shader shows near the camera (D-852).

Downloads eight photographed surfaces from Poly Haven (CC0) into
`.cache/materials/` and writes `data/terrain/materials.png`: eight square
tiles, one under the other, in the order of `Material` in
`crates/sortie-render/src/materials.rs`. RGB is the colour divided by the
tile's own average and halved, so 0.5 means "as the map's tint says"; alpha is
the height, stretched to the full range. Large blotches are taken out, because
they are what makes a repeated tile visible.
"""

import io
import pathlib
import sys
import time

import numpy as np
import requests
from PIL import Image

LAYERS = [
    # name, Poly Haven asset, share of the contrast that is kept
    ("rock", "rock_face_03", 0.95),
    ("scree", "rocks_ground_01", 0.70),
    ("desert", "dry_ground_rocks", 0.80),
    ("grass", "sparse_grass", 0.75),
    ("forest", "forrest_ground_01", 0.75),
    ("sand", "gravelly_sand", 0.80),
    ("snow", "snow_02", 0.30),
    ("heath", "aerial_rocks_01", 0.70),
]
SIZE = 512
CACHE = pathlib.Path(".cache/materials")
OUT = pathlib.Path("data/terrain/materials.png")
AGENT = {"User-Agent": "terrain-bake/1.0"}


def get(url: str) -> bytes:
    for attempt in range(5):
        r = requests.get(url, headers=AGENT, timeout=60)
        if r.ok:
            return r.content
        time.sleep(2 + 3 * attempt)
    sys.exit(f"{url}: {r.status_code}")


def picture(asset: str, kinds: tuple[str, ...]) -> Image.Image:
    path = CACHE / f"{asset}_{kinds[0].lower()}.png"
    if not path.is_file():
        files = requests.get(f"https://api.polyhaven.com/files/{asset}", headers=AGENT, timeout=60).json()
        kind = next(k for k in kinds if k in files)
        path.write_bytes(get(files[kind]["1k"]["png"]["url"]))
    return Image.open(path)


def wrap_blur(a: np.ndarray, sigma: float) -> np.ndarray:
    """Gaussian blur that wraps round, so that tiles still tile."""
    n = a.shape[0]
    f = np.fft.fftfreq(n)
    g = np.exp(-2 * (np.pi * sigma) ** 2 * (f[:, None] ** 2 + f[None, :] ** 2))
    if a.ndim == 3:
        return np.stack([wrap_blur(a[..., k], sigma) for k in range(a.shape[2])], -1)
    return np.fft.ifft2(np.fft.fft2(a) * g).real


def layer(asset: str, contrast: float) -> np.ndarray:
    rgb = picture(asset, ("Diffuse",)).convert("RGB").resize((SIZE, SIZE), Image.Resampling.BOX)
    c = np.asarray(rgb).astype(np.float64) / 255.0
    lin = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    broad = wrap_blur(lin @ np.array([0.2126, 0.7152, 0.0722]), SIZE / 7)[..., None]
    lin = lin / np.maximum(broad, 1e-3)
    # Hues are kept as differences from the tile's own average hue; the
    # map's tint gives the rest.
    lum = lin @ np.array([0.2126, 0.7152, 0.0722])
    hue = lin / np.maximum(lum, 0.02)[..., None]
    hue = 1.0 + 0.5 * (hue - hue.mean(axis=(0, 1)))
    lum = np.maximum(1.0 + contrast * (lum / lum.mean() - 1.0), 0.05)
    lin = np.maximum(lum[..., None] * hue, 0.0)
    raw = np.asarray(picture(asset, ("Displacement",)).resize((SIZE, SIZE), Image.Resampling.BOX))
    h = raw.astype(np.float64)
    if h.ndim == 3:
        h = h[..., 0]
    h = h - 0.7 * wrap_blur(h, SIZE / 7)
    lo, hi = np.percentile(h, [0.5, 99.5])
    h = np.clip((h - lo) / (hi - lo), 0, 1)
    out = np.concatenate([np.clip(lin * 0.5, 0, 1), h[..., None]], -1)
    return (out * 255 + 0.5).astype(np.uint8)


def main() -> None:
    CACHE.mkdir(parents=True, exist_ok=True)
    tiles = [layer(asset, contrast) for _, asset, contrast in LAYERS]
    buf = io.BytesIO()
    Image.fromarray(np.concatenate(tiles, 0), "RGBA").save(buf, "PNG", optimize=True)
    OUT.write_bytes(buf.getvalue())
    print(f"{OUT}: {len(buf.getvalue()) / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
