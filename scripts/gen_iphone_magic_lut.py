#!/usr/bin/env python3
"""Generate luts/iphone_magic.cube - a 33^3 3D LUT encoding an iPhone-like hue twist.

The LUT is applied in display-referred sRGB space at the end of the vcam pipeline
(after tone curve, HSL bands, sharpening). It encodes subtle, tasteful shifts:

  * smoothstep-feathered sky/teal twist (blues -> teal, slightly desaturated)
  * smoothstep-feathered foliage green -> yellow-green, slightly desaturated
  * skin protection (red/orange band: hue +0.8 deg, saturation cap via smoothstep)
  * golden, luma-preserving split-tone highlights toward ~43 deg
  * cool-teal shadow bias (B>G>R), gated to zero at V=0
  * anchored endpoints (0->0, 1->1)

Color-only: no value curve (shoulder + PCHIP already shape tone).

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


def smoothstep(a, b, x):
    if b == a:
        return 0.0 if x < a else 1.0
    t = clamp((x - a) / (b - a))
    return t * t * (3.0 - 2.0 * t)


def twist(r, g, b):
    # Anchor endpoints exactly so blacks/whites never lift or clip.
    if r == 0.0 and g == 0.0 and b == 0.0:
        return 0.0, 0.0, 0.0
    if r == 1.0 and g == 1.0 and b == 1.0:
        return 1.0, 1.0, 1.0
    rl, gl, bl = srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b)
    y = 0.2126 * rl + 0.7152 * gl + 0.0722 * bl
    h, s, v = rgb_to_hsv(r, g, b)

    nh = h
    ns = s
    nv = v

    # sky/teal: 200-255 deg, smoothstep-feathered window
    if 200.0 <= h <= 255.0:
        w = smoothstep(200.0, 212.0, h) * smoothstep(255.0, 243.0, h)
        w = clamp(w, 0.0, 1.0)
        nh = nh - 5.0 * w
        ns = ns * (1.0 - 0.07 * w)

    # foliage: 85-140 deg (toward yellow), smoothstep-feathered window
    if 85.0 <= h <= 140.0:
        w = smoothstep(85.0, 97.0, h) * smoothstep(140.0, 128.0, h)
        w = clamp(w, 0.0, 1.0)
        nh = nh - 5.0 * w
        ns = ns * (1.0 - 0.08 * w)

    # skin protection: 12-42 deg
    if 12.0 <= h <= 42.0:
        w = smoothstep(12.0, 16.0, h) * smoothstep(42.0, 38.0, h)
        w = clamp(w, 0.0, 1.0)
        nh = nh + 0.8 * w
        ns = ns - 0.10 * smoothstep(0.55, 0.9, ns) * w

    # golden highlights: luma-preserving split-tone toward ~43 deg
    my = smoothstep(0.60, 0.65, y) * (1.0 - smoothstep(0.88, 0.92, y))
    mc = smoothstep(0.05, 0.15, s)
    mw = clamp(my * mc, 0.0, 1.0)
    if mw > 0.0:
        nh = nh + (43.0 - nh) * (0.35 * mw)
        ns = ns + (0.07 - ns) * (0.5 * mw)
        ns = clamp(ns, 0.0, 1.0)

    ns = clamp(ns, 0.0, 1.0)
    nr, ng, nb = hsv_to_rgb(nh, ns, nv)

    # cool-teal shadow bias (gated to zero at V=0)
    mask = smoothstep(0.0, 0.08, y) * (1.0 - smoothstep(0.12, 0.35, y))
    nr = clamp(nr + 0.000 * mask)
    ng = clamp(ng + 0.003 * mask)
    nb = clamp(nb + 0.006 * mask)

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
