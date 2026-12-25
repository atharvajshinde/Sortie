#!/usr/bin/env python3
"""Takes the sun out of the satellite colour of a map (D-854).

The photographs were taken around half past ten in the morning. Their slopes
towards the sun are bright, those away from it dark, and mountains throw
shadows. The game has a sun of its own, so that light must go. This script
finds where the sun stood from the picture and the slopes of the map, traces
the shadows over the height data, fits how much darker each kind of ground
got, and divides that out. Haze is taken off as the darkest value of each
channel.

  python3 scripts/delight_albedo.py data/terrain/sierra data/terrain/nordland

It changes albedo.png and outer_albedo.png in place and marks them, and
leaves marked files alone. Needs numpy and Pillow.
"""

import math
import re
import sys
from pathlib import Path

import numpy as np
from PIL import Image, PngImagePlugin

Image.MAX_IMAGE_PIXELS = None
MARK = "sortie-delit"
# Class codes in the alpha of the colour, 0 to 1.
WATER, ROCK, OPEN, SNOW, FOREST = 0.0, 0.25, 0.5, 0.78, 1.0


def linear(b):
    t = np.arange(256, dtype=np.float32) / 255
    return np.where(t <= 0.04045, t / 12.92, ((t + 0.055) / 1.055) ** 2.4).astype(np.float32)[b]


def srgb(c):
    c = np.clip(c, 0, 1)
    s = np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)
    return (s * 255 + 0.5).astype(np.uint8)


def resized(a, n):
    im = Image.fromarray(a.astype(np.float32), mode="F")
    return np.asarray(im.resize((n, n), Image.BILINEAR))


def blurred(a, r):
    """Mean over a square of 2r+1 texels."""
    for axis in (0, 1):
        p = np.pad(a, [(r + 1, r) if k == axis else (0, 0) for k in (0, 1)], mode="edge")
        c = np.cumsum(p, axis=axis, dtype=np.float64)
        n = a.shape[axis]
        hi = np.take(c, range(2 * r + 1, 2 * r + 1 + n), axis=axis)
        a = ((hi - np.take(c, range(n), axis=axis)) / (2 * r + 1)).astype(np.float32)
    return a


def sun_vector(az, el):
    a, e = math.radians(az), math.radians(el)
    # x east, z south, y up.
    return math.cos(e) * math.sin(a), math.sin(e), -math.cos(e) * math.cos(a)


def shadow(h, cell, az, el):
    """How deep each point lies under the shadow of the ground, metres."""
    sx, sy, sz = sun_vector(az, el)
    run = math.hypot(sx, sz)
    n = h.shape[0]
    deep = np.zeros_like(h)
    top = float(h.max())
    for k in range(1, 400):
        d = cell * k * (1 + k / 120)
        rise = d * sy / run
        if rise > top - float(h.min()):
            break
        dx, dz = round(d * sx / run / cell), round(d * sz / run / cell)
        j = np.clip(np.arange(n) + dz, 0, n - 1)
        i = np.clip(np.arange(n) + dx, 0, n - 1)
        deep = np.maximum(deep, h[np.ix_(j, i)] - rise - h)
    return deep


def fit_sun(lum, nrm, h, cell, use):
    """Direction whose light and shadows explain most of the brightness."""
    k = 4
    lum, h, use = lum[::k, ::k], h[::k, ::k], use[::k, ::k]
    n = [c[::k, ::k] for c in nrm]
    best = (-1.0, 0, 0)
    for el in range(20, 73, 5):
        for az in range(95, 191, 8):
            s = sun_vector(az, el)
            c = np.maximum(n[0] * s[0] + n[1] * s[1] + n[2] * s[2], 0)
            c = c * (1 - np.clip(shadow(h, cell * k, az, el) / 40, 0, 1))
            best = max(best, (float(np.corrcoef(c[use], lum[use])[0, 1]), az, el))
    return best


def lift_shadows(out, seen, code):
    """Fills what is still dark and blue, which is shadow that the heights
    miss, with the colour of the lit ground around it. Dark without being
    blue in the photograph `seen` is a wood or a meadow and stays."""
    n = out.shape[0]
    small = 1024
    lum = out @ np.float32([0.2126, 0.7152, 0.0722])
    ratio = seen[..., 2] / np.maximum(0.5 * (seen[..., 0] + seen[..., 1]), 1e-4)
    leafy = np.clip((0.98 - ratio) / 0.18, 0, 1)
    land = resized(((code > 0.12) & (code < 0.7)).astype(np.float32), small)
    level = resized(lum, small)
    # The lit ground around: what is above the average.
    mean = blurred(level * land, 14) / (blurred(land, 14) + 1e-3)
    lit = land * (level > mean)
    weight = blurred(lit, 14) + 1e-3
    around = np.dstack([resized(blurred(resized(out[..., c], small) * lit, 14) / weight, n) for c in range(3)])
    ref = around @ np.float32([0.2126, 0.7152, 0.0722])
    dark = np.clip((0.60 - lum / np.maximum(ref, 1e-4)) / 0.28, 0, 1) * (1 - leafy)
    dark *= (code > 0.12) & (code < 0.7)
    dark = blurred(dark, 1)
    # Keep the ledges and cracks seen inside the shadow.
    inside = blurred(lum * dark, 5) / (blurred(dark, 5) + 1e-3)
    grain = np.clip(lum / np.maximum(inside, 1e-4), 0.6, 1.5) ** 0.7
    print(f"  {100 * (dark > 0.5).mean():.1f}% lifted out of shadow")
    for c in range(3):
        out[..., c] += (around[..., c] * 0.78 * grain - out[..., c]) * dark


def delight(folder, prefix, desc):
    path = folder / f"{prefix}albedo.png"
    im = Image.open(path)
    if MARK in im.info:
        print(f"{path}: done before")
        return
    raw = np.asarray(im.convert("RGBA"))
    n = raw.shape[0]
    rgb, code = linear(raw[..., :3]), raw[..., 3] / 255.0
    spec = re.search(
        re.escape(f'"{prefix}height.png"') + r",\s*spacing_m: ([\d.]+),\s*min_m: ([-\d.]+),\s*max_m: ([-\d.]+)", desc
    )
    cell, low, high = map(float, spec.groups())
    h = np.asarray(Image.open(folder / f"{prefix}height.png")).astype(np.float32)[:-1, :-1]
    h = low + h / 65535 * (high - low)
    size = min(n, 2048)
    h = resized(h, size)
    cell *= 2048 / size
    gz, gx = np.gradient(h, cell)
    up = 1 / np.sqrt(1 + gx * gx + gz * gz)
    nrm = (-gx * up, up, -gz * up)
    lum = resized(rgb @ np.float32([0.2126, 0.7152, 0.0722]), size)
    kind = np.asarray(Image.fromarray(raw[..., 3]).resize((size, size), Image.NEAREST)) / 255.0
    land = kind > 0.12
    bare = land & (kind < 0.62)

    haze = np.percentile(rgb[code > 0.12], 0.3, axis=0) * 0.5
    r, az, el = fit_sun(lum, nrm, h, cell, bare)
    s = sun_vector(az, el)
    cos = np.maximum(nrm[0] * s[0] + nrm[1] * s[1] + nrm[2] * s[2], 0)
    dark = np.clip(shadow(h, cell, az, el) / 25.0, 0, 1)
    print(f"{path}: sun at {az} deg, {el} deg high (r = {r:.2f}), {100 * (dark > 0.5)[land].mean():.1f}% in shadow, haze {haze}")

    # Brightness = place * (sky + sun * cos * lit). `place` is a wide mean, so
    # that pale and dark country do not count as light.
    light = np.ones_like(lum)
    ids = [ROCK, OPEN, SNOW, FOREST]
    near = np.argmin(np.abs(kind[..., None] - np.float32(ids)), axis=-1)
    drive = cos * (1 - dark)
    for k in range(4):
        m = land & (near == k)
        if m.sum() < 5000:
            continue
        w = blurred(m.astype(np.float32), 24) + 1e-3
        mean = blurred(lum * m, 24) / w
        level = blurred(drive * m, 24) / w
        x = (drive - level)[m]
        y = (lum / np.maximum(mean, 1e-4))[m] - 1
        # Slope of relative brightness over the drive, from its middle.
        keep = np.abs(y) < 1.2
        b = float((x[keep] * y[keep]).sum() / (x[keep] ** 2).sum())
        # The same as gain over sky light, for the usual level.
        base = max(1 - b * float(np.median(level[m])), 0.18)
        b = max(b, 0.0)
        light[m] = (base + b * drive[m]) / (base + b * s[1])
        print(f"  {['rock', 'open', 'snow', 'forest'][k]}: sky {base:.2f}, sun {b:.2f}")
    # The heights are coarser than the picture; keep its edges.
    light = np.clip(blurred(light, 1), 0.35, 1.5)
    gain = resized(1 / light, n)
    out = (rgb - haze) / (1 - haze)
    # Shadows are lit by the blue sky: warm what is lifted out of them.
    warm = np.clip(gain - 1, 0, 1.5)[..., None] * np.float32([0.05, 0.0, -0.09])
    out = out * gain[..., None] * (1 + warm)
    lift_shadows(out, rgb, code)
    # As bright on the whole as before.
    luma = np.float32([0.2126, 0.7152, 0.0722])
    ground = code > 0.12
    out *= float(np.median(rgb[ground] @ luma) / np.median(out[ground] @ luma))
    shore = np.clip((code - 0.02) / 0.2, 0, 1)[..., None]
    out = rgb + (out - rgb) * shore
    done = np.dstack([srgb(out), raw[..., 3]])
    info = PngImagePlugin.PngInfo()
    info.add_text(MARK, f"sun {az} {el}")
    Image.fromarray(done).save(path, optimize=False, compress_level=9, pnginfo=info)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for name in sys.argv[1:]:
        folder = Path(name)
        desc = (folder / "terrain.ron").read_text()
        for prefix in ("", "outer_"):
            delight(folder, prefix, desc)


if __name__ == "__main__":
    main()
