#!/usr/bin/env python3
"""Generate luts/iphone_magic.cube - a 33^3 3D LUT encoding an iPhone-like hue twist.

The LUT is applied in display-referred sRGB space at the end of the vcam pipeline
(after tone curve, HSL bands, sharpening). It encodes subtle, tasteful shifts:

  * warm/golden highlight push (high luminance -> +R, -B)
  * sky/teal twist (blues -> cyan/teal, slightly desaturated)
  * foliage green -> yellow-green, slightly desaturated
  * skin protection (red/orange band kept stable, saturation capped)
  * mild filmic contrast (shadows lifted a touch, highlights rolled)

Stdlib only. Run:  python3 gen_iphone_magic_lut.py  (writes iphone_magic.cube next to it,
or pass an output path as argv[1]).
"""
import os
import sys
import math

SIZE = 33


def clamp(x, lo=0.0, hi=1.0):
    return max(lo, min(hi, x))


def srgb_to_linear(v):
    v = clamp(v)
    if v <= 0.04045:
        return v / 12.92
    return ((v + 0.055) / 1.055) ** 2.4


def linear_to_srgb(v):
    v = clamp(v)
    if v <= 0.0031308:
        return 12.92 * v
    return 1.055 * (v ** (1.0 / 2.4)) - 0.055


def rgb_to_hsv(r, g, b):
    mx = max(r, g, b)
    mn = min(r, g, b)
    d = mx - mn
    if mx == 0:
        return 0.0, 0.0, 0.0
    s = d / mx
    if d == 0:
        h = 0.0
    elif mx == r:
        h = ((g - b) / d) % 6.0
    elif mx == g:
        h = (b - r) / d + 2.0
    else:
        h = (r - g) / d + 4.0
    h *= 60.0
    if h < 0.0:
        h += 360.0
    return h, s, mx


def hsv_to_rgb(h, s, v):
    if s <= 0.0:
        return v, v, v
    h = (h % 360.0) / 60.0
    i = int(math.floor(h))
    f = h - i
    p = v * (1.0 - s)
    q = v * (1.0 - s * f)
    t = v * (1.0 - s * (1.0 - f))
    i = i % 6
    if i == 0:
        return v, t, p
    if i == 1:
        return q, v, p
    if i == 2:
        return p, v, t
    if i == 3:
        return p, q, v
    if i == 4:
        return t, p, v
    return v, p, q


def twist(r, g, b):
    # Work in linear light for the luminance math, but hue/sat in a perceptual
    #-ish space. Input/output are sRGB-encoded display values.
    rl, gl, bl = srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b)
    lum = 0.2126 * rl + 0.7152 * gl + 0.0722 * bl
    h, s, v = rgb_to_hsv(r, g, b)

    # --- filmic contrast on value (very mild) ---
    # lift shadows, roll highlights
    nv = v
    if v < 0.5:
        nv = v + 0.02 * (0.5 - v)
    else:
        nv = v - 0.015 * (v - 0.5)
    nv = clamp(nv)

    # --- hue twist rules ---
    nh = h
    ns = s
    # sky/teal: blues (200-260) -> cyan/teal, slightly desaturated
    if 195.0 <= h <= 265.0:
        w = 1.0 - abs(h - 230.0) / 35.0
        w = clamp(w, 0.0, 1.0)
        nh = h - 8.0 * w          # toward cyan
        ns = s * (1.0 - 0.12 * w)
    # foliage: greens (90-150) -> yellow-green, slightly desaturated
    if 90.0 <= h <= 150.0:
        w = 1.0 - abs(h - 120.0) / 30.0
        w = clamp(w, 0.0, 1.0)
        nh = h + 6.0 * w          # toward yellow
        ns = s * (1.0 - 0.10 * w)
    # warm highlights: high luminance -> gold push
    if lum > 0.55:
        tw = (lum - 0.55) / 0.45
        tw = clamp(tw)
        # rotate hue of warm-ish pixels toward gold (38-45 deg)
        if 20.0 <= h <= 70.0 or h >= 330.0:
            nh = nh + (42.0 - h) * 0.18 * tw if 20.0 <= h <= 70.0 else nh
        # global warm bias on highlights
        ns = ns * (1.0 - 0.05 * tw)
    # skin protection: red/orange band (0-45) saturation cap, hue stable
    if 0.0 <= h <= 45.0:
        ns = min(ns, 0.72)
        # slight warmth
        nh = nh + 1.0

    ns = clamp(ns, 0.0, 1.0)
    nr, ng, nb = hsv_to_rgb(nh, ns, nv)

    # --- highlight warmth in RGB (additive, subtle) ---
    if lum > 0.6:
        tw = (lum - 0.6) / 0.4
        tw = clamp(tw)
        nr = clamp(nr + 0.03 * tw)
        nb = clamp(nb - 0.02 * tw)

    # --- shadow lift (filmic) ---
    if lum < 0.25:
        sl = (0.25 - lum) / 0.25
        sl = clamp(sl)
        nr = clamp(nr + 0.012 * sl)
        ng = clamp(ng + 0.010 * sl)
        nb = clamp(nb + 0.014 * sl)

    return nr, ng, nb


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "luts", "iphone_magic.cube")
    os.makedirs(os.path.dirname(out) or ".", exist_ok=True)
    lines = []
    lines.append('TITLE "VCAM iPhone Magic"')
    lines.append(f"LUT_3D_SIZE {SIZE}")
    lines.append("DOMAIN_MIN 0.0 0.0 0.0")
    lines.append("DOMAIN_MAX 1.0 1.0 1.0")
    # r varies fastest
    for bi in range(SIZE):
        for gi in range(SIZE):
            for ri in range(SIZE):
                r = ri / (SIZE - 1)
                g = gi / (SIZE - 1)
                b = bi / (SIZE - 1)
                nr, ng, nb = twist(r, g, b)
                lines.append(f"{nr:.6f} {ng:.6f} {nb:.6f}")
    with open(out, "w") as f:
        f.write("\n".join(lines) + "\n")
    print(f"wrote {out} ({SIZE}^3 = {SIZE**3} entries)")


if __name__ == "__main__":
    main()
