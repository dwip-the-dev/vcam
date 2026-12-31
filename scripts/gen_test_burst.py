#!/usr/bin/env python3
"""Generate a synthetic RAW16 (little-endian, RGGB) burst for vcam_cli testing."""

import argparse
import json
import math
import os
import random
import struct
import sys

try:
    import numpy as np
    HAS_NUMPY = True
except Exception:
    np = None
    HAS_NUMPY = False

BLACK = 64
WHITE = 1023


def _ensure_dir(p):
    os.makedirs(p, exist_ok=True)


def _iso_choices(rng):
    return rng.choice([100, 125, 160, 200])


def _wb(rng):
    return [round(rng.uniform(0.95, 1.05), 3), 1.0, round(rng.uniform(0.95, 1.05), 3)]


def scene_rgb_numpy(W, H, frame_idx, n_frames, obj_pos):
    xs = np.arange(W, dtype=np.float64)
    ys = np.arange(H, dtype=np.float64)
    X, Y = np.meshgrid(xs, ys)

    # sky gradient blue -> warm
    t = Y / max(H - 1, 1)
    R = 0.28 * (1 - t) + 0.92 * t
    G = 0.48 * (1 - t) + 0.68 * t
    B = 0.88 * (1 - t) + 0.42 * t
    R = R + 0.03 * np.sin(X * 0.004)
    G = G + 0.02 * np.cos(X * 0.006)
    B = B + 0.04 * np.sin(Y * 0.003)

    # building facade
    x0, x1 = 0.15 * W, 0.85 * W
    y0, y1 = 0.30 * H, 0.80 * H
    bmask = (X >= x0) & (X < x1) & (Y >= y0) & (Y < y1)
    R = np.where(bmask, 0.72, R)
    G = np.where(bmask, 0.68, G)
    B = np.where(bmask, 0.60, B)

    # window grid
    lx = X - x0
    ly = Y - y0
    cell_x, cell_y = 48.0, 36.0
    mx, my = 8.0, 6.0
    wx = np.mod(lx, cell_x)
    wy = np.mod(ly, cell_y)
    wmask = bmask & (wx > mx) & (wx < cell_x - mx) & (wy > my) & (wy < cell_y - my)
    R = np.where(wmask, 0.12, R)
    G = np.where(wmask, 0.18, G)
    B = np.where(wmask, 0.32, B)

    # foliage region bottom-left
    fx0, fx1 = 0.0, 0.38 * W
    fy0, fy1 = 0.58 * H, 1.0 * H
    fmask = (X >= fx0) & (X < fx1) & (Y >= fy0) & (Y < fy1) & (~bmask)
    tex = 0.5 + 0.22 * np.sin(0.07 * X) * np.cos(0.09 * Y) \
        + 0.12 * np.sin(0.23 * X + 0.17 * Y) \
        + 0.08 * np.cos(0.41 * X - 0.31 * Y)
    tex = np.clip(tex, 0.0, 1.0)
    fR = 0.18 * (0.6 + 0.8 * tex)
    fG = 0.42 * (0.6 + 0.8 * tex)
    fB = 0.16 * (0.6 + 0.8 * tex)
    R = np.where(fmask, fR, R)
    G = np.where(fmask, fG, G)
    B = np.where(fmask, fB, B)

    # moving object
    ox, oy = obj_pos
    radius = 0.03 * min(W, H)
    omask = (X - ox) ** 2 + (Y - oy) ** 2 <= radius ** 2
    R = np.where(omask, 0.85, R)
    G = np.where(omask, 0.22, G)
    B = np.where(omask, 0.12, B)

    R = np.clip(R, 0.0, 1.0)
    G = np.clip(G, 0.0, 1.0)
    B = np.clip(B, 0.0, 1.0)
    return R, G, B


def bilinear_sample_numpy(R, G, B, sx, sy):
    H, W = R.shape
    xs = np.arange(W, dtype=np.float64) + float(sx)
    ys = np.arange(H, dtype=np.float64) + float(sy)
    Xs, Ys = np.meshgrid(xs, ys)
    x0 = np.floor(Xs).astype(np.int64)
    y0 = np.floor(Ys).astype(np.int64)
    x1 = np.clip(x0 + 1, 0, W - 1)
    y1 = np.clip(y0 + 1, 0, H - 1)
    x0 = np.clip(x0, 0, W - 1)
    y0 = np.clip(y0, 0, H - 1)
    wx = Xs - np.floor(Xs)
    wy = Ys - np.floor(Ys)

    def samp(arr):
        a = arr[y0, x0]
        b = arr[y0, x1]
        c = arr[y1, x0]
        d = arr[y1, x1]
        return (1 - wx) * (1 - wy) * a + wx * (1 - wy) * b + (1 - wx) * wy * c + wx * wy * d

    return samp(R), samp(G), samp(B)


def gaussian_blur_numpy(arr, sigma):
    if sigma <= 0:
        return arr
    radius = int(math.ceil(3.0 * sigma))
    ks = np.arange(-radius, radius + 1, dtype=np.float64)
    kernel = np.exp(-0.5 * (ks / sigma) ** 2)
    kernel = kernel / kernel.sum()
    out = np.apply_along_axis(lambda row: np.convolve(row, kernel, mode="same"), 1, arr)
    out = np.apply_along_axis(lambda col: np.convolve(col, kernel, mode="same"), 0, out)
    return out


def generate_numpy(W, H, n_frames, out_dir, seed):
    rng = random.Random(seed)
    shifts = [(rng.uniform(-6.0, 6.0), rng.uniform(-6.0, 6.0)) for _ in range(n_frames)]
    obj_positions = []
    for f in range(n_frames):
        frac = 0.0 if n_frames == 1 else f / (n_frames - 1)
        ox = 0.2 * W + 0.6 * W * frac
        oy = 0.45 * H + 0.1 * H * math.sin(frac * math.pi * 2.0)
        obj_positions.append((ox, oy))

    metas = []
    for f in range(n_frames):
        iso = 100.0
        exposure_ns = 10000000
        wb = [1.0, 1.0, 1.0]
        metas.append({
            "index": f,
            "file": "frame_{:02d}.raw".format(f),
            "iso": iso,
            "exposure_ns": exposure_ns,
            "wb": wb,
            "cfa": "RGGB",
            "black": BLACK,
            "white": WHITE,
            "shift_px": [round(shifts[f][0], 4), round(shifts[f][1], 4)],
            "object_px": [round(obj_positions[f][0], 2), round(obj_positions[f][1], 2)],
        })

    for f in range(n_frames):
        sx, sy = shifts[f]
        R, G, B = scene_rgb_numpy(W, H, f, n_frames, obj_positions[f])
        # bilinear sub-pixel shift sampling
        R, G, B = bilinear_sample_numpy(R, G, B, sx, sy)
        # lens blur
        R = gaussian_blur_numpy(R, 1.2)
        G = gaussian_blur_numpy(G, 1.2)
        B = gaussian_blur_numpy(B, 1.2)
        R = np.clip(R, 0.0, 1.0)
        G = np.clip(G, 0.0, 1.0)
        B = np.clip(B, 0.0, 1.0)

        # Bayer sampling
        I = np.zeros((H, W), dtype=np.float64)
        I[0::2, 0::2] = R[0::2, 0::2]
        I[0::2, 1::2] = G[0::2, 1::2]
        I[1::2, 0::2] = G[1::2, 0::2]
        I[1::2, 1::2] = B[1::2, 1::2]

        val = BLACK + I * (WHITE - BLACK)
        signal = np.clip(val - BLACK, 0.0, None)
        rng_np = np.random.default_rng(seed * 1000 + f)
        shot = rng_np.poisson(lam=signal).astype(np.float64)
        read_noise = rng_np.normal(0.0, 2.0, size=(H, W))
        noisy = BLACK + shot + read_noise
        noisy = np.clip(noisy, 0.0, WHITE)
        raw = np.round(noisy).astype(np.uint16)

        # write little-endian
        path = os.path.join(out_dir, metas[f]["file"])
        with open(path, "wb") as fh:
            fh.write(raw.astype("<u2").tobytes())

    manifest = {
        "width": W,
        "height": H,
        "frames": n_frames,
        "cfa": "RGGB",
        "black": BLACK,
        "white": WHITE,
        "files": [m["file"] for m in metas],
        "frame_meta": metas,
    }
    with open(os.path.join(out_dir, "manifest.json"), "w") as fh:
        json.dump(manifest, fh, indent=2)


def _pure_scene(W, H, obj_pos):
    R = [0.0] * (W * H)
    G = [0.0] * (W * H)
    B = [0.0] * (W * H)
    ox, oy = obj_pos
    radius = 0.03 * min(W, H)
    radius2 = radius * radius
    for y in range(H):
        for x in range(W):
            idx = y * W + x
            t = y / max(H - 1, 1)
            r = 0.28 * (1 - t) + 0.92 * t + 0.03 * math.sin(x * 0.004)
            g = 0.48 * (1 - t) + 0.68 * t + 0.02 * math.cos(x * 0.006)
            b = 0.88 * (1 - t) + 0.42 * t + 0.04 * math.sin(y * 0.003)

            # building
            if 0.15 * W <= x < 0.85 * W and 0.30 * H <= y < 0.80 * H:
                r, g, b = 0.72, 0.68, 0.60
                lx = x - 0.15 * W
                ly = y - 0.30 * H
                cell_x, cell_y = 48.0, 36.0
                mx, my = 8.0, 6.0
                wx = lx % cell_x
                wy = ly % cell_y
                if mx < wx < cell_x - mx and my < wy < cell_y - my:
                    r, g, b = 0.12, 0.18, 0.32

            # foliage
            if 0.0 <= x < 0.38 * W and 0.58 * H <= y < 1.0 * H:
                if not (0.15 * W <= x < 0.85 * W and 0.30 * H <= y < 0.80 * H):
                    tex = 0.5 + 0.22 * math.sin(0.07 * x) * math.cos(0.09 * y) \
                        + 0.12 * math.sin(0.23 * x + 0.17 * y) \
                        + 0.08 * math.cos(0.41 * x - 0.31 * y)
                    tex = min(1.0, max(0.0, tex))
                    fR = 0.18 * (0.6 + 0.8 * tex)
                    fG = 0.42 * (0.6 + 0.8 * tex)
                    fB = 0.16 * (0.6 + 0.8 * tex)
                    r, g, b = fR, fG, fB

            # object
            if (x - ox) ** 2 + (y - oy) ** 2 <= radius2:
                r, g, b = 0.85, 0.22, 0.12

            R[idx] = min(1.0, max(0.0, r))
            G[idx] = min(1.0, max(0.0, g))
            B[idx] = min(1.0, max(0.0, b))
    return R, G, B


def _bilinear_sample_pure(R, G, B, W, H, sx, sy):
    outR = [0.0] * (W * H)
    outG = [0.0] * (W * H)
    outB = [0.0] * (W * H)
    for y in range(H):
        for x in range(W):
            src_x = x + sx
            src_y = y + sy
            x0 = int(math.floor(src_x))
            y0 = int(math.floor(src_y))
            x1 = min(x0 + 1, W - 1)
            y1 = min(y0 + 1, H - 1)
            x0 = min(max(x0, 0), W - 1)
            y0 = min(max(y0, 0), H - 1)
            wx = src_x - math.floor(src_x)
            wy = src_y - math.floor(src_y)
            idx = y * W + x
            for arr, out in ((R, outR), (G, outG), (B, outB)):
                a = arr[y0 * W + x0]
                b = arr[y0 * W + x1]
                c = arr[y1 * W + x0]
                d = arr[y1 * W + x1]
                out[idx] = (1 - wx) * (1 - wy) * a + wx * (1 - wy) * b + (1 - wx) * wy * c + wx * wy * d
    return outR, outG, outB


def _blur_pure(arr, W, H, sigma):
    if sigma <= 0:
        return list(arr)
    radius = int(math.ceil(3.0 * sigma))
    ks = list(range(-radius, radius + 1))
    kernel = [math.exp(-0.5 * (k / sigma) ** 2) for k in ks]
    s = sum(kernel)
    kernel = [k / s for k in kernel]
    # horizontal
    tmp = [0.0] * (W * H)
    for y in range(H):
        for x in range(W):
            acc = 0.0
            for ki, k in enumerate(ks):
                xx = min(max(x + k, 0), W - 1)
                acc += arr[y * W + xx] * kernel[ki]
            tmp[y * W + x] = acc
    out = [0.0] * (W * H)
    for y in range(H):
        for x in range(W):
            acc = 0.0
            for ki, k in enumerate(ks):
                yy = min(max(y + k, 0), H - 1)
                acc += tmp[yy * W + x] * kernel[ki]
            out[y * W + x] = acc
    return out


def generate_pure(W, H, n_frames, out_dir, seed):
    rng = random.Random(seed)
    shifts = [(rng.uniform(-6.0, 6.0), rng.uniform(-6.0, 6.0)) for _ in range(n_frames)]
    obj_positions = []
    for f in range(n_frames):
        frac = 0.0 if n_frames == 1 else f / (n_frames - 1)
        ox = 0.2 * W + 0.6 * W * frac
        oy = 0.45 * H + 0.1 * H * math.sin(frac * math.pi * 2.0)
        obj_positions.append((ox, oy))

    metas = []
    for f in range(n_frames):
        iso = 100.0
        exposure_ns = 10000000
        wb = [1.0, 1.0, 1.0]
        metas.append({
            "index": f,
            "file": "frame_{:02d}.raw".format(f),
            "iso": iso,
            "exposure_ns": exposure_ns,
            "wb": wb,
            "cfa": "RGGB",
            "black": BLACK,
            "white": WHITE,
            "shift_px": [round(shifts[f][0], 4), round(shifts[f][1], 4)],
            "object_px": [round(obj_positions[f][0], 2), round(obj_positions[f][1], 2)],
        })

    for f in range(n_frames):
        sx, sy = shifts[f]
        R, G, B = _pure_scene(W, H, obj_positions[f])
        R, G, B = _bilinear_sample_pure(R, G, B, W, H, sx, sy)
        R = _blur_pure(R, W, H, 1.2)
        G = _blur_pure(G, W, H, 1.2)
        B = _blur_pure(B, W, H, 1.2)
        R = [min(1.0, max(0.0, v)) for v in R]
        G = [min(1.0, max(0.0, v)) for v in G]
        B = [min(1.0, max(0.0, v)) for v in B]

        # Bayer sample + noise
        import random as _r
        rstate = _r.Random(seed * 1000 + f)
        raw_vals = [0] * (W * H)
        for y in range(H):
            for x in range(W):
                idx = y * W + x
                if y % 2 == 0 and x % 2 == 0:
                    I = R[idx]
                elif y % 2 == 0 and x % 2 == 1:
                    I = G[idx]
                elif y % 2 == 1 and x % 2 == 0:
                    I = G[idx]
                else:
                    I = B[idx]
                val = BLACK + I * (WHITE - BLACK)
                signal = max(0.0, val - BLACK)
                # approximate Poisson shot noise by Gaussian with variance signal
                shot_noise = rstate.gauss(0.0, math.sqrt(max(signal, 1.0)))
                read_noise = rstate.gauss(0.0, 2.0)
                noisy = val + shot_noise + read_noise
                noisy = min(WHITE, max(0.0, noisy))
                raw_vals[idx] = int(round(noisy))

        path = os.path.join(out_dir, metas[f]["file"])
        with open(path, "wb") as fh:
            for v in raw_vals:
                fh.write(struct.pack("<H", v))

    manifest = {
        "width": W,
        "height": H,
        "frames": n_frames,
        "cfa": "RGGB",
        "black": BLACK,
        "white": WHITE,
        "files": [m["file"] for m in metas],
        "frame_meta": metas,
    }
    with open(os.path.join(out_dir, "manifest.json"), "w") as fh:
        json.dump(manifest, fh, indent=2)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--width", type=int, default=1024)
    ap.add_argument("--height", type=int, default=768)
    ap.add_argument("--frames", type=int, default=5)
    ap.add_argument("--out-dir", default="burst")
    ap.add_argument("--seed", type=int, default=12345)
    args = ap.parse_args()

    if args.width <= 0 or args.height <= 0 or args.frames <= 0:
        print("invalid dimensions/frames", file=sys.stderr)
        sys.exit(2)

    _ensure_dir(args.out_dir)

    if HAS_NUMPY:
        generate_numpy(args.width, args.height, args.frames, args.out_dir, args.seed)
    else:
        generate_pure(args.width, args.height, args.frames, args.out_dir, args.seed)
    print("generated {} frames in {}".format(args.frames, args.out_dir))


if __name__ == "__main__":
    main()