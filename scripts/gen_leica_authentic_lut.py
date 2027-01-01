#!/usr/bin/env python3
"""Generate luts/leica_authentic.cube - a 17^3 3D LUT (Leica-inspired).

Stdlib only. Run: python3 scripts/gen_leica_authentic_lut.py [output_path]
"""
import os
import sys
import math

SIZE = 17


def clamp(x, lo=0.0, hi=1.0):
    return max(lo, min(hi, x))


def srgb_to_linear(v):
    v = clamp(v)
    if v <= 0.04045:
        return v / 12.92
    return ((v + 0.055) / 1.055) ** 2.4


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


def twist(r, g, b):
    rl, gl, bl = srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b)
    y = 0.2126 * rl + 0.7152 * gl + 0.0722 * bl
    h, s, _ = rgb_to_hsv(r, g, b)

    sm = 1.0 - (0.0 if y <= 0 else (y / 0.5 if y < 0.5 else 1.0))
    # smoothstep(0,.5,y)
    def ss(a, bb, x):
        if bb == a:
            return 0.0 if x < a else 1.0
        t = clamp((x - a) / (bb - a))
        return t * t * (3 - 2 * t)
    sm = 1.0 - ss(0.0, 0.5, y)
    hm = ss(0.5, 1.0, y)

    skin = (15.0 <= h <= 45.0) and s > 0.18
    scale = 0.3 if skin else 1.0

    # cool shadows
    r = r + (-0.006) * sm * scale
    g = g + (0.002) * sm * scale
    b = b + (0.010) * sm * scale
    # warm highlights
    r = r + (0.012) * hm * scale
    g = g + (0.004) * hm * scale
    b = b + (-0.008) * hm * scale

    # per-channel slope 1.05 about .5
    r = 0.5 + 1.05 * (r - 0.5)
    g = 0.5 + 1.05 * (g - 0.5)
    b = 0.5 + 1.05 * (b - 0.5)

    # soft shoulder > .8
    def shoulder(v):
        if v <= 0.8:
            return v
        return 0.8 + (v - 0.8) * 0.7
    r = shoulder(clamp(r))
    g = shoulder(clamp(g))
    b = shoulder(clamp(b))

    return clamp(r), clamp(g), clamp(b)


def main():
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "..", "presets", "luts", "leica_authentic.cube")
    out = os.path.abspath(out)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    lines = []
    lines.append('TITLE "VCAM Leica Authentic"')
    lines.append(f"LUT_3D_SIZE {SIZE}")
    lines.append("DOMAIN_MIN 0.0 0.0 0.0")
    lines.append("DOMAIN_MAX 1.0 1.0 1.0")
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
