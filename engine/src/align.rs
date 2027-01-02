//! Multi-scale pyramid tile registration, sub-pixel refinement and frame
//! sharpness scoring.

use crate::ffi::{F16Plane, vcam_downsample2_f32, vcam_lk_refine_green, vcam_robust_sad_rect_f32, vcam_sad_rect_f32};
use crate::f16::f32_to_f16;

/// Coarse luma pyramid. Level 0 is half resolution (w/2 x h/2), each further
/// level is half of the previous one. All levels store radiance-normalised luma.
#[derive(Clone)]
pub struct Pyramid {
    pub dims: Vec<(usize, usize)>,
    pub levels: Vec<Vec<f32>>,
    pub sharpness: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Shift {
    /// Frame coordinates = anchor coordinates + (dx, dy), in full-res pixels.
    pub dx: f32,
    pub dy: f32,
    pub confidence: f32,
    pub rmse: f32,
}

#[inline]
pub fn cfa_color(cfa: u8, x: usize, y: usize) -> usize {
    let px = x & 1;
    let py = y & 1;
    match cfa {
        0 => if py == 0 { if px == 0 { 0 } else { 1 } } else if px == 0 { 1 } else { 2 }, // RGGB
        1 => if py == 0 { if px == 0 { 1 } else { 0 } } else if px == 0 { 2 } else { 1 }, // GRBG
        2 => if py == 0 { if px == 0 { 1 } else { 2 } } else if px == 0 { 0 } else { 1 }, // GBRG
        _ => if py == 0 { if px == 0 { 2 } else { 1 } } else if px == 0 { 1 } else { 0 }, // BGGR
    }
}

pub fn cfa_from_str(s: &str) -> Result<u8, String> {
    match s.trim().to_ascii_uppercase().as_str() {
        "RGGB" => Ok(0),
        "GRBG" => Ok(1),
        "GBRG" => Ok(2),
        "BGGR" => Ok(3),
        other => Err(format!("unknown CFA pattern '{other}' (expected RGGB/GRBG/GBRG/BGGR)")),
    }
}

/// Build a full-resolution green luma plane (f16, radiance-referred).
pub fn green_plane_f16(raw16: &[u8], w: usize, h: usize, cfa: u8, black: f32, inv_range: f32, rel_gain: f32) -> F16Plane {
    let mut out = F16Plane::new(w, h);
    let n = w * h;
    if raw16.len() < n * 2 {
        return out;
    }
    let px = |x: usize, y: usize| -> f32 {
        let x = x.min(w - 1);
        let y = y.min(h - 1);
        let lo = raw16[(y * w + x) * 2] as f32;
        let hi = raw16[(y * w + x) * 2 + 1] as f32;
        let raw = lo + hi * 256.0;
        ((raw - black) * inv_range).max(0.0) * rel_gain
    };
    for y in 0..h {
        for x in 0..w {
            let c = cfa_color(cfa, x, y);
            let v = if c == 1 {
                px(x, y)
            } else {
                // interpolate green: average of the green neighbours around this R/B site
                let gy: Vec<f32> = [(0i32, -1i32), (0, 1), (-1, 0), (1, 0)]
                    .iter()
                    .filter_map(|&(dx, dy)| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                            None
                        } else if cfa_color(cfa, nx as usize, ny as usize) == 1 {
                            Some(px(nx as usize, ny as usize))
                        } else {
                            None
                        }
                    })
                    .collect();
                if gy.is_empty() { px(x, y) } else { gy.iter().sum::<f32>() / gy.len() as f32 }
            };
            out.data[y * w + x] = f32_to_f16(v);
        }
    }
    out
}

fn downsample_f32(src: &[f32], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<f32> {
    let mut dst = vec![0.0f32; dw * dh];
    unsafe {
        vcam_downsample2_f32(src.as_ptr(), sw as i32, sh as i32, dst.as_mut_ptr(), dw as i32, dh as i32);
    }
    dst
}

fn laplacian_sharpness(luma: &[f32], w: usize, h: usize) -> f32 {
    if w < 8 || h < 8 {
        return 0.0;
    }
    let x0 = w / 16;
    let x1 = w - x0;
    let y0 = h / 16;
    let y1 = h - y0;
    let mut sum = 0.0f64;
    let mut energy = 0.0f64;
    let mut cnt = 0usize;
    for y in y0.max(1)..y1.min(h - 1) {
        let row = &luma[y * w..(y + 1) * w];
        let up = &luma[(y - 1) * w..y * w];
        let dn = &luma[(y + 1) * w..(y + 2) * w];
        for x in x0.max(1)..x1.min(w - 1) {
            let lap = 4.0 * row[x] - up[x] - dn[x] - row[x - 1] - row[x + 1];
            energy += (lap * lap) as f64;
            sum += row[x] as f64;
            cnt += 1;
        }
    }
    if cnt == 0 {
        return 0.0;
    }
    let mean = (sum / cnt as f64) as f32;
    let lvar = (energy / cnt as f64) as f32;
    // variance of Laplacian, normalised by mean luminance so exposure does not bias it
    lvar / (mean + 0.03)
}

/// Build the 4-level coarse pyramid from a raw16 frame (half-res base).
pub fn build_pyramid_from_raw(raw16: &[u8], w: usize, h: usize, _cfa: u8, black: f32, inv_range: f32, rel_gain: f32) -> Pyramid {
    let hw = (w / 2).max(1);
    let hh = (h / 2).max(1);
    let mut l0 = vec![0.0f32; hw * hh];
    let n = w * h;
    if raw16.len() >= n * 2 {
        let lin = |x: usize, y: usize| -> f32 {
            let x = x.min(w - 1);
            let y = y.min(h - 1);
            let raw = raw16[(y * w + x) * 2] as f32 + raw16[(y * w + x) * 2 + 1] as f32 * 256.0;
            ((raw - black) * inv_range).max(0.0) * rel_gain
        };
        // Green-average each 2x2 CFA cell.
        for y in 0..hh {
            for x in 0..hw {
                let bx = x * 2;
                let by = y * 2;
                let g = (lin(bx, by) + lin(bx + 1, by) + lin(bx, by + 1) + lin(bx + 1, by + 1)) * 0.25;
                l0[y * hw + x] = g;
            }
        }
    }
    let sharpness = laplacian_sharpness(&l0, hw, hh);
    let mut dims = vec![(hw, hh)];
    let mut levels = vec![l0];
    while dims.len() < 4 {
        let (pw, ph) = *dims.last().unwrap();
        if pw < 48 || ph < 48 {
            break;
        }
        let dw = pw / 2;
        let dh = ph / 2;
        let d = downsample_f32(levels.last().unwrap(), pw, ph, dw, dh);
        dims.push((dw, dh));
        levels.push(d);
    }
    Pyramid { dims, levels, sharpness }
}

/// Coarse-to-fine robust SAD translation search.
///
/// A small set of candidate shifts is propagated across pyramid levels (top-4
/// beam) and every candidate is searched over a +-search radius at each level.
/// Keeping several hypotheses is what makes the search robust against periodic
/// textures (fences, tiles, foliage) where a single greedy path can lock onto a
/// wrong alias. Returns the shift in full-resolution pixels (anchor -> frame).
pub fn estimate_shift_coarse(anchor: &Pyramid, frame: &Pyramid) -> Shift {
    let nlev = anchor.levels.len().min(frame.levels.len());
    if nlev == 0 {
        return Shift::default();
    }
    const BEAM: usize = 4;
    // (score, dx, dy) in the coordinate system of the previous level
    let mut cands: Vec<(f32, i32, i32)> = vec![(0.0, 0, 0)];
    let debug = std::env::var_os("VCAM_DEBUG_ALIGN").is_some();
    for lvl in (0..nlev).rev() {
        let (w, h) = anchor.dims[lvl];
        if w < 8 || h < 8 {
            continue;
        }
        let a = &anchor.levels[lvl];
        let b = &frame.levels[lvl];
        let wi = w as i32;
        let hi = h as i32;
        let border = 2i32;
        let mx = (wi / 16).max(2);
        let my = (hi / 16).max(2);
        let eval = |dx: i32, dy: i32| -> f32 {
            let x0 = mx.max(-dx + border);
            let x1 = (wi - mx).min(wi - dx - border);
            let y0 = my.max(-dy + border);
            let y1 = (hi - my).min(hi - dy - border);
            if x1 - x0 < 8 || y1 - y0 < 8 {
                return f32::MAX;
            }
            let sad = unsafe {
                vcam_robust_sad_rect_f32(
                    a.as_ptr(), b.as_ptr(), wi, hi, wi, hi,
                    dx, dy, x0, y0, x1 - x0, y1 - y0, 0.20,
                )
            };
            sad / ((x1 - x0) * (y1 - y0)) as f32
        };
        let (rad, first) = if lvl == nlev - 1 { (8i32, true) } else { (2i32, false) };
        let mut next: Vec<(f32, i32, i32)> = Vec::new();
        for &(_, cx, cy) in cands.iter() {
            let (bx, by) = if first { (0, 0) } else { (cx * 2, cy * 2) };
            for oy in -rad..=rad {
                for ox in -rad..=rad {
                    let (dx, dy) = (bx + ox, by + oy);
                    next.push((eval(dx, dy), dx, dy));
                }
            }
        }
        // Always keep the zero-motion lineage alive at the finest level.
        if lvl == 0 {
            next.push((eval(0, 0), 0, 0));
        }
        next.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
        next.dedup_by(|x, y| x.1 == y.1 && x.2 == y.2);
        next.truncate(BEAM);
        if debug {
            eprintln!("[align] lvl={lvl} dims={}x{} beam={:?}", w, h, next);
        }
        cands = next;
    }
    let best = cands.first().map(|c| (c.1, c.2)).unwrap_or((0, 0));
    let fdx = best.0 as f32 * 2.0;
    let fdy = best.1 as f32 * 2.0;
    // sanity: reject absurd shifts (> 4% of the frame on either axis).
    // A handheld burst should never move more than a few percent per frame;
    // anything larger is a mis-match that would warp/streak the output.
    let max_shift = anchor.dims[0].0 as f32 * 2.0 * 0.04;
    if fdx.abs() > max_shift || fdy.abs() > max_shift {
        return Shift { dx: 0.0, dy: 0.0, confidence: 0.05, rmse: 0.5 };
    }
    Shift { dx: fdx, dy: fdy, confidence: 0.6, rmse: 0.05 }
}

/// Per-tile shift field using a caller-supplied global shift (avoids recomputing
/// the coarse search). Falls back to computing the coarse shift when none is given.
pub fn estimate_shift_tiles_with_global(anchor: &Pyramid, frame: &Pyramid, tile_size: usize, global: Shift) -> Vec<Shift> {
    let nlev = anchor.levels.len().min(frame.levels.len());
    if nlev == 0 {
        return Vec::new();
    }
    let lvl = 0usize;
    let (w, h) = anchor.dims[lvl];
    if w < 8 || h < 8 {
        return Vec::new();
    }
    let a = &anchor.levels[lvl];
    let b = &frame.levels[lvl];
    let ts = tile_size.max(8) / 2; // level-0 (half-res) tile size
    let ts = ts.max(8);
    let tiles_x = w.div_ceil(ts);
    let tiles_y = h.div_ceil(ts);
    let ghx = (global.dx / 2.0).round() as i32;
    let ghy = (global.dy / 2.0).round() as i32;
    let mut out = Vec::with_capacity(tiles_x * tiles_y);
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let x0 = (tx * ts) as i32;
            let y0 = (ty * ts) as i32;
            let tw = ts.min(w - x0 as usize) as i32;
            let th = ts.min(h - y0 as usize) as i32;
            if tw < 4 || th < 4 {
                out.push(global);
                continue;
            }
            let mut best = (f32::MAX, ghx, ghy);
            // Reduced neighbourhood (+-1) around the global hypothesis.
            for oy in -1i32..=1 {
                for ox in -1i32..=1 {
                    let dx = ghx + ox;
                    let dy = ghy + oy;
                    let rx0 = (x0 + 2).max(-dx + 2);
                    let rx1 = (x0 + tw - 2).min(w as i32 - dx - 2);
                    let ry0 = (y0 + 2).max(-dy + 2);
                    let ry1 = (y0 + th - 2).min(h as i32 - dy - 2);
                    if rx1 - rx0 < 4 || ry1 - ry0 < 4 {
                        continue;
                    }
                    let sad = unsafe {
                        vcam_robust_sad_rect_f32(
                            a.as_ptr(), b.as_ptr(), w as i32, h as i32, w as i32, h as i32,
                            dx, dy, rx0, ry0, rx1 - rx0, ry1 - ry0, 0.20,
                        )
                    } / ((rx1 - rx0) * (ry1 - ry0)) as f32;
                    if sad < best.0 {
                        best = (sad, dx, dy);
                    }
                }
            }
            let conf = if best.0.is_finite() { (1.0 - (best.0 / 0.5).min(1.0)).max(0.1) } else { 0.1 };
            out.push(Shift { dx: best.1 as f32 * 2.0, dy: best.2 as f32 * 2.0, confidence: conf, rmse: best.0 });
        }
    }
    // Sanity clamp: a per-tile shift that deviates too far from the global
    // shift is almost certainly a mis-match. Fall back to the global shift.
    let limit = 24.0f32;
    for s in out.iter_mut() {
        if (s.dx - global.dx).abs() > limit || (s.dy - global.dy).abs() > limit {
            *s = global;
        }
    }
    // Use global shift for all tiles when confidence is high.
    if global.confidence >= 0.85 {
        for s in out.iter_mut() {
            *s = global;
        }
    }
    out
}

/// Per-tile coarse shift field (HDR+ style). Returns one `Shift` per tile of
/// `tile_size` pixels on the level-0 (half-res) pyramid grid, searched in a
/// small neighbourhood around the global coarse estimate. Shifts are in
/// full-resolution pixels (anchor -> frame).
pub fn estimate_shift_tiles(anchor: &Pyramid, frame: &Pyramid, tile_size: usize) -> Vec<Shift> {
    let global = estimate_shift_coarse(anchor, frame);
    estimate_shift_tiles_with_global(anchor, frame, tile_size, global)
}

/// Refine a full-resolution shift with robust Lucas-Kanade on green luma planes.
pub fn refine_shift_lk(ref_g: &F16Plane, cur_g: &F16Plane, initial: Shift) -> Shift {
    let w = ref_g.w.min(cur_g.w);
    let h = ref_g.h.min(cur_g.h);
    if w < 64 || h < 64 {
        return initial;
    }
    let mut dx = initial.dx;
    let mut dy = initial.dy;
    let mut inliers = 0.0f32;
    let mut rmse = 0.0f32;
    let stride = 2i32;
    // keep the initial integer shift within bounds so bilinear sampling stays valid
    let lim = (w as f32) * 0.1;
    dx = dx.clamp(-lim, lim);
    dy = dy.clamp(-lim, lim);
    unsafe {
        vcam_lk_refine_green(
            ref_g.data.as_ptr(), cur_g.data.as_ptr(), w as i32, h as i32,
            &mut dx, &mut dy, 5, stride, &mut inliers, &mut rmse,
        );
    }
    if !dx.is_finite() || !dy.is_finite() {
        return initial;
    }
    let expected = ((w as i32 / stride) * (h as i32 / stride)) as f32;
    let inlier_ratio = (inliers / expected.max(1.0)).clamp(0.0, 1.0);
    let conf = ((0.08 - rmse.min(0.08)) / 0.08 * 0.7 + 0.3 * inlier_ratio.min(1.0)).clamp(0.0, 1.0);
    Shift { dx, dy, confidence: conf, rmse }
}

/// Compute central-difference gradients of a luma plane.
pub fn gradients(luma: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let n = w * h;
    let mut gx = vec![0.0f32; n];
    let mut gy = vec![0.0f32; n];
    if luma.len() < n {
        return (gx, gy);
    }
    for y in 0..h {
        for x in 0..w {
            let xl = x.saturating_sub(1);
            let xr = (x + 1).min(w.saturating_sub(1));
            let yu = y.saturating_sub(1);
            let yd = (y + 1).min(h.saturating_sub(1));
            gx[y * w + x] = (luma[y * w + xr] - luma[y * w + xl]) * 0.5;
            gy[y * w + x] = (luma[yd * w + x] - luma[yu * w + x]) * 0.5;
        }
    }
    (gx, gy)
}

/// Smoothed 2x2 structure tensor field (sxx, sxy, syy) from a luma plane.
/// Each component is a 3x3 box sum of the corresponding outer product of gradients.
pub fn structure_tensor(luma: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = w * h;
    let (gx, gy) = gradients(luma, w, h);
    let mut ox = vec![0.0f32; n];
    let mut oy = vec![0.0f32; n];
    let mut oxy = vec![0.0f32; n];
    for i in 0..n {
        ox[i] = gx[i] * gx[i];
        oy[i] = gy[i] * gy[i];
        oxy[i] = gx[i] * gy[i];
    }
    let smooth = |src: &[f32]| -> Vec<f32> {
        let mut dst = vec![0.0f32; n];
        for y in 0..h {
            for x in 0..w {
                let mut s = 0.0f32;
                let mut c = 0u32;
                for dy in -1i32..=1 {
                    let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    for dx in -1i32..=1 {
                        let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        s += src[yy * w + xx];
                        c += 1;
                    }
                }
                dst[y * w + x] = s / c as f32;
            }
        }
        dst
    };
    (smooth(&ox), smooth(&oxy), smooth(&oy))
}

/// Aliases for structure tensor computation.
pub fn compute_structure_tensor(luma: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    structure_tensor(luma, w, h)
}
pub fn structure_tensor_field(luma: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    structure_tensor(luma, w, h)
}

/// Anisotropy A in [1, 2] from a 2x2 structure tensor.
pub fn anisotropy(sxx: f32, sxy: f32, syy: f32) -> f32 {
    let tr = sxx + syy;
    if tr <= 1e-8 {
        return 1.0;
    }
    let disc = ((sxx - syy).powi(2) + 4.0 * sxy * sxy).sqrt();
    let lambda1 = (tr + disc) * 0.5;
    let lambda2 = (tr - disc).max(0.0) * 0.5;
    let a = 1.0 + (lambda1 - lambda2).max(0.0).sqrt() / (lambda1 + lambda2).max(1e-8);
    a.clamp(1.0, 2.0)
}
pub fn anisotropy_from_tensor(sxx: f32, sxy: f32, syy: f32) -> f32 {
    anisotropy(sxx, sxy, syy)
}

/// Anisotropic Gaussian weight exp(-0.5 d^T Omega^-1 d).
pub fn anisotropic_gaussian_weight(dx: f32, dy: f32, sxx: f32, sxy: f32, syy: f32) -> f32 {
    let a = sxx + 1e-3;
    let b = sxy;
    let c = syy + 1e-3;
    let det = a * c - b * b;
    if det <= 1e-12 {
        return (-0.5 * (dx * dx + dy * dy)).exp();
    }
    let inv00 = c / det;
    let inv01 = -b / det;
    let inv11 = a / det;
    let q = inv00 * dx * dx + 2.0 * inv01 * dx * dy + inv11 * dy * dy;
    (-0.5 * q).exp()
}
// Aliases
pub fn anisotropic_gaussian(dx: f32, dy: f32, sxx: f32, sxy: f32, syy: f32) -> f32 {
    anisotropic_gaussian_weight(dx, dy, sxx, sxy, syy)
}
pub fn anisotropic_kernel(dx: f32, dy: f32, sxx: f32, sxy: f32, syy: f32) -> f32 {
    anisotropic_gaussian_weight(dx, dy, sxx, sxy, syy)
}
pub fn anisotropic_kernel_weight(dx: f32, dy: f32, sxx: f32, sxy: f32, syy: f32) -> f32 {
    anisotropic_gaussian_weight(dx, dy, sxx, sxy, syy)
}
pub fn kernel_regression_weight(dx: f32, dy: f32, sxx: f32, sxy: f32, syy: f32) -> f32 {
    anisotropic_gaussian_weight(dx, dy, sxx, sxy, syy)
}

/// Noise-corrected robustness R in [0, 1] for a frame relative to a reference.
/// Operates on luma planes; returns per-pixel robustness after a 5x5 min.
pub fn noise_corrected_robustness(ref_luma: &[f32], cur_luma: &[f32], w: usize, h: usize) -> Vec<f32> {
    let n = w * h;
    let mut out = vec![0.0f32; n];
    if ref_luma.len() < n || cur_luma.len() < n {
        return out;
    }
    for y in 0..h {
        for x in 0..w {
            // 3x3 local stats
            let mut sr = 0.0f32; let mut sc = 0.0f32;
            let mut vr = 0.0f32; let mut vc = 0.0f32;
            let mut cnt = 0u32;
            for dy in -1i32..=1 {
                let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                for dx in -1i32..=1 {
                    let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let i = yy * w + xx;
                    sr += ref_luma[i];
                    sc += cur_luma[i];
                    cnt += 1;
                }
            }
            let mr = sr / cnt as f32;
            let mc = sc / cnt as f32;
            for dy in -1i32..=1 {
                let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                for dx in -1i32..=1 {
                    let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let i = yy * w + xx;
                    let dr = ref_luma[i] - mr;
                    let dc = cur_luma[i] - mc;
                    vr += dr * dr;
                    vc += dc * dc;
                }
            }
            let stdr = (vr / cnt as f32).sqrt().max(1e-4);
            let stdc = (vc / cnt as f32).sqrt().max(1e-4);
            let sigma_p = (stdr * stdr + stdc * stdc).sqrt().max(1e-4);
            let sigma_t = 0.02f32.max(0.01 * mr);
            let sigma_c = sigma_p.max(sigma_t);
            let d_p = (mr - mc).abs();
            let d_c = d_p.powi(3) / (d_p * d_p + sigma_t * sigma_t).max(1e-8);
            let d = d_c;
            let sigma = sigma_c;
            let s = 2.0f32;
            let t = 0.12f32;
            let r = (s * (-d * d / (sigma * sigma)).exp() - t).clamp(0.0, 1.0);
            out[y * w + x] = r;
        }
    }
    // 5x5 min
    let mut minmap = out.clone();
    for y in 0..h {
        for x in 0..w {
            let mut m = out[y * w + x];
            for dy in -2i32..=2 {
                let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                for dx in -2i32..=2 {
                    let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    m = m.min(out[yy * w + xx]);
                }
            }
            minmap[y * w + x] = m;
        }
    }
    minmap
}
pub fn robustness_weight(ref_luma: &[f32], cur_luma: &[f32], w: usize, h: usize) -> Vec<f32> {
    noise_corrected_robustness(ref_luma, cur_luma, w, h)
}
pub fn noise_robustness(ref_luma: &[f32], cur_luma: &[f32], w: usize, h: usize) -> Vec<f32> {
    noise_corrected_robustness(ref_luma, cur_luma, w, h)
}
pub fn robust_weight(ref_luma: &[f32], cur_luma: &[f32], w: usize, h: usize) -> Vec<f32> {
    noise_corrected_robustness(ref_luma, cur_luma, w, h)
}

/// Low-pass (3x3 box) green-plane refinement entry point.
pub fn refine_shift_lk_anisotropic(ref_g: &crate::ffi::F16Plane, cur_g: &crate::ffi::F16Plane, initial: Shift) -> Shift {
    use crate::f16::f16_to_f32;
    let w = ref_g.w.min(cur_g.w);
    let h = ref_g.h.min(cur_g.h);
    if w < 8 || h < 8 {
        return initial;
    }
    let smooth = |plane: &crate::ffi::F16Plane| -> crate::ffi::F16Plane {
        let mut out = crate::ffi::F16Plane::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let mut s = 0.0f32;
                let mut c = 0u32;
                for dy in -1i32..=1 {
                    let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    for dx in -1i32..=1 {
                        let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        s += f16_to_f32(plane.data[yy * plane.w + xx]);
                        c += 1;
                    }
                }
                out.data[y * w + x] = crate::f16::f32_to_f16(s / c as f32);
            }
        }
        out
    };
    let r = smooth(ref_g);
    let c = smooth(cur_g);
    refine_shift_lk(&r, &c, initial)
}

/// Sub-pixel shift estimation for a tile at a single pyramid level is handled by
/// the global search; this helper exposes the C SAD kernel for tests.
pub fn sad_between(a: &[f32], b: &[f32], w: usize, h: usize, dx: i32, dy: i32) -> f32 {
    let x0 = (0i32.max(-dx) + 2).min(w as i32);
    let x1 = ((w as i32).min(w as i32 - dx) - 2).max(0);
    let y0 = (0i32.max(-dy) + 2).min(h as i32);
    let y1 = ((h as i32).min(h as i32 - dy) - 2).max(0);
    if x1 <= x0 || y1 <= y0 {
        return f32::MAX;
    }
    unsafe {
        let s = vcam_sad_rect_f32(
            a.as_ptr(), b.as_ptr(), w as i32, h as i32, w as i32, h as i32,
            dx, dy, x0, y0, x1 - x0, y1 - y0,
        );
        s / ((x1 - x0) * (y1 - y0)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_luma(w: usize, h: usize, shift: (f32, f32)) -> (Vec<f32>, Vec<f32>) {
        // structured pattern with edges in both directions
        let f = |x: f32, y: f32| -> f32 {
            let mut v = 0.25f32;
            if ((x * 0.11).sin() * (y * 0.07).cos()) > 0.0 { v += 0.25; }
            let bx = (x * 0.031).floor();
            let by = (y * 0.043).floor();
            v += 0.12 * ((bx * 13.0 + by * 7.0).sin());
            v += 0.08 * (((x + y) * 0.19).sin());
            v.clamp(0.02, 1.0)
        };
        let a: Vec<f32> = (0..w * h).map(|i| f((i % w) as f32, (i / w) as f32)).collect();
        // b is a shifted copy: b(x + sx, y + sy) = a(x, y)  => b(x,y) = a(x-sx, y-sy)
        let b: Vec<f32> = (0..w * h)
            .map(|i| {
                let x = (i % w) as f32 - shift.0;
                let y = (i / w) as f32 - shift.1;
                f(x, y)
            })
            .collect();
        (a, b)
    }

    fn pyramid_from_l0(l0: Vec<f32>, w: usize, h: usize) -> Pyramid {
        let mut dims = vec![(w, h)];
        let mut levels = vec![l0];
        while dims.len() < 4 {
            let (pw, ph) = *dims.last().unwrap();
            if pw < 48 || ph < 48 { break; }
            let d = downsample_f32(levels.last().unwrap(), pw, ph, pw / 2, ph / 2);
            dims.push((pw / 2, ph / 2));
            levels.push(d);
        }
        let sharpness = laplacian_sharpness(&levels[0], w, h);
        Pyramid { dims, levels, sharpness }
    }

    #[test]
    fn coarse_and_lk_recover_shift() {
        let hw = 256usize;
        let hh = 192usize;
        // coarse pyramid is in half-res pixels; simulate a 3.4px full-res shift = 1.7 half-res px
        let (a, b) = synth_luma(hw, hh, (1.7, -1.2));
        let pa = pyramid_from_l0(a, hw, hh);
        let pb = pyramid_from_l0(b, hw, hh);
        let coarse = estimate_shift_coarse(&pa, &pb);
        // coarse returns full-res px = 2 * half-res estimate, expect close to (3.4, -2.4)
        assert!((coarse.dx - 3.4).abs() <= 4.0, "coarse dx {}", coarse.dx);
        assert!((coarse.dy + 2.4).abs() <= 4.0, "coarse dy {}", coarse.dy);

        // LK on full-res green planes (f16) recovers the sub-pixel shift precisely
        let fw = 384usize;
        let fh = 256usize;
        let (fa, fb) = synth_luma(fw, fh, (3.4, -2.4));
        let to_f16 = |v: &[f32]| F16Plane { w: fw, h: fh, data: v.iter().map(|&x| f32_to_f16(x)).collect() };
        let ra = to_f16(&fa);
        let rb = to_f16(&fb);
        let init = Shift { dx: coarse.dx, dy: coarse.dy, confidence: 0.6, rmse: 0.05 };
        let refined = refine_shift_lk(&ra, &rb, init);
        assert!((refined.dx - 3.4).abs() < 0.25, "refined dx {} (init {})", refined.dx, coarse.dx);
        assert!((refined.dy + 2.4).abs() < 0.25, "refined dy {} (init {})", refined.dy, coarse.dy);
    }

    #[test]
    fn sad_is_minimal_at_true_shift() {
        let (w, h) = (96usize, 64usize);
        let (a, b) = synth_luma(w, h, (2.0, -1.0));
        let s_true = sad_between(&a, &b, w, h, 2, -1);
        let s_false = sad_between(&a, &b, w, h, 0, 0);
        assert!(s_true < 0.02, "sad at true shift = {s_true}");
        assert!(s_false > s_true * 3.0);
    }

    #[test]
    fn tile_shifts_have_expected_count() {
        let hw = 128usize;
        let hh = 96usize;
        let (a, b) = synth_luma(hw, hh, (1.7, -1.2));
        let pa = pyramid_from_l0(a, hw, hh);
        let pb = pyramid_from_l0(b, hw, hh);
        let shifts = estimate_shift_tiles(&pa, &pb, 32);
        assert!(!shifts.is_empty());
        assert!(shifts.iter().all(|s| s.dx.is_finite() && s.dy.is_finite()));
    }

    #[test]
    fn sharpness_rejects_blurred_frame() {
        let (w, h) = (128usize, 96usize);
        let (a, _) = synth_luma(w, h, (0.0, 0.0));
        // box blur 3x3
        let mut blur = vec![0.0f32; w * h];
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let mut s = 0.0;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        s += a[((y as i32 + dy) as usize) * w + (x as i32 + dx) as usize];
                    }
                }
                blur[y * w + x] = s / 9.0;
            }
        }
        let sa = laplacian_sharpness(&a, w, h);
        let sb = laplacian_sharpness(&blur, w, h);
        assert!(sa > sb * 1.5, "sharp {sa} vs blurred {sb}");
    }
}
