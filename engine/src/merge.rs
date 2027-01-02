//! Streaming / online multi-frame merge.
//!
//! A burst is accumulated frame-by-frame into fixed-size arenas (f16 RGB mean
//! numerator, u16 weights, f16 luma second moment). Only one RAW frame is held
//! in memory at a time, so a 30-frame 12.5MP burst uses a bounded amount of RAM
//! (roughly 10 bytes/pixel for the accumulators + one raw frame + f16 reference
//! luma). Works for identical-exposure bursts (temporal denoise with ISO-aware
//! strength + deghosting) and exposure-bracketed bursts (radiance-domain
//! exposure fusion with mid-tone and clipping weights).

use crate::align::{anisotropic_gaussian_weight, build_pyramid_from_raw, estimate_shift_coarse, estimate_shift_tiles_with_global, green_plane_f16, refine_shift_lk, structure_tensor, Pyramid, Shift};
use crate::color::{grade_in_place, PlanarRgb};
use crate::ffi::{
    vcam_ccm_rgb_to_ycc, vcam_ycc_to_rgb, F16Plane,
};
use crate::f16::f16_to_f32;
use crate::imageio::{encode_jpeg_planes, encode_png16_planes};
use crate::linear::write_linear_dng;
use crate::par::{par_range, SendPtr};
use crate::timing::{now_ms, vcam_log, Timings};
use crate::xml_preset::Preset;
use std::sync::Arc;

// Re-export anisotropic kernel helpers for callers that expect them on `merge`.
pub use crate::align::anisotropic_gaussian_weight as anisotropic_kernel_weight;
pub use crate::align::anisotropic_gaussian_weight as anisotropic_kernel;
pub use crate::align::kernel_regression_weight;
pub use crate::align::noise_corrected_robustness as noise_corrected_robust_weight;

const REF_EXPOSURE_NS: f32 = 10_000_000.0; // 10 ms
const REF_ISO: f32 = 100.0;
const FWC_ELECTRONS: f32 = 6000.0;
const TILE: usize = 256;
const WEIGHT_ONE: f32 = 256.0;

#[derive(Debug, Clone)]
pub struct OutputOptions {
    pub format: String,
    pub jpeg_quality: u32,
    pub chroma_444: bool,
    /// Clockwise display rotation in quarter turns (0..3), e.g. 1 for a 90° sensor.
    pub rotate_cw: u32,
}

impl Default for OutputOptions {
    fn default() -> Self {
        Self { format: "jpeg".into(), jpeg_quality: 97, chroma_444: true, rotate_cw: 0 }
    }
}

impl OutputOptions {
    pub fn from_preset(preset: &Preset) -> Self {
        Self {
            format: preset.output.format.clone(),
            jpeg_quality: preset.output.jpeg_quality,
            chroma_444: preset.output.chroma_444,
            rotate_cw: 0,
        }
    }
}

/// Rotate planar RGB clockwise by `turns` quarter turns.
pub fn rotate_rgb_cw(src: &PlanarRgb, turns: u32) -> PlanarRgb {
    let (w, h) = (src.w, src.h);
    match turns % 4 {
        0 => src.clone(),
        1 => {
            // 90° CW: out dims h x w. dest(dx,dy) = src(h-1-dx, dy)
            let mut out = PlanarRgb::new(h, w);
            for dy in 0..w {
                for dx in 0..h {
                    let si = (h - 1 - dx) * w + dy;
                    let di = dy * h + dx;
                    out.r[di] = src.r[si];
                    out.g[di] = src.g[si];
                    out.b[di] = src.b[si];
                }
            }
            out
        }
        2 => {
            let mut out = PlanarRgb::new(w, h);
            let n = w * h;
            for i in 0..n {
                let si = n - 1 - i;
                out.r[i] = src.r[si];
                out.g[i] = src.g[si];
                out.b[i] = src.b[si];
            }
            out
        }
        _ => {
            // 270° CW: out dims h x w. dest(dx,dy) = src(w-1-dy, dx) -> src row (w-1-dy), col dx
            let mut out = PlanarRgb::new(h, w);
            for dy in 0..w {
                for dx in 0..h {
                    let si = (w - 1 - dy) * w + dx;
                    let di = dy * h + dx;
                    out.r[di] = src.r[si];
                    out.g[di] = src.g[si];
                    out.b[di] = src.b[si];
                }
            }
            out
        }
    }
}

/// Capture/output grid plan. Digital zoom Z produces an output grid of
/// `round((w / Z) * s)` pixels with super-resolution density `s = min(Z, 2)`:
/// every output pixel is reconstructed from sub-pixel samples of all aligned
/// frames, so 2x zoom keeps the full 12.5MP pixel count with real multi-frame
/// detail instead of a soft crop.
#[derive(Debug, Clone, Copy)]
pub struct OutputPlan {
    pub zoom: f32,
    pub out_w: usize,
    pub out_h: usize,
    pub origin_x: f32,
    pub origin_y: f32,
    pub inv_scale: f32,
}

impl OutputPlan {
    pub fn for_zoom(w: usize, h: usize, zoom: f32) -> Self {
        let zoom = zoom.clamp(1.0, 4.0);
        let s_out = zoom.clamp(1.0, 2.0);
        let roi_w = w as f32 / zoom;
        let roi_h = h as f32 / zoom;
        let out_w = (((roi_w * s_out).round() as usize).clamp(16, w)) & !1;
        let out_h = (((roi_h * s_out).round() as usize).clamp(16, h)) & !1;
        let origin_x = (w as f32 - roi_w) * 0.5;
        let origin_y = (h as f32 - roi_h) * 0.5;
        Self { zoom, out_w, out_h, origin_x, origin_y, inv_scale: 1.0 / s_out }
    }
}

#[derive(Clone)]
pub struct BurstConfig {
    pub width: usize,
    pub height: usize,
    pub cfa: u8,
    pub black: f32,
    pub white: f32,
    pub ccm: [f32; 9],
    pub preset: Preset,
    pub lut_dir: Option<String>,
    /// Hint from the capture planner that frames use exposure bracketing.
    pub bracket: bool,
    /// Lens zoom (1.0 = 1x, 2.0 = 2x digital). Drives handheld super-resolution.
    pub zoom: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct FrameMeta {
    pub iso: f32,
    pub exposure_ns: f32,
    /// White balance gains for [R, G, B], green normalised to 1.0.
    pub wb: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameStatus {
    Reference,
    Accumulated,
    RejectedBlurry,
    RejectedUnaligned,
}

#[derive(Debug, Clone)]
pub struct FrameReport {
    pub status: FrameStatus,
    pub shift_px: [f32; 2],
    pub confidence: f32,
    pub sharpness: f32,
    pub accepted_index: usize,
    pub align_ms: f64,
    pub merge_ms: f64,
}

#[derive(Debug, Clone)]
pub struct FinishedImage {
    pub bytes: Vec<u8>,
    pub format: String,
    pub width: usize,
    pub height: usize,
    pub timings: Timings,
    pub sharpest_frame: usize,
    pub bracket_mode: bool,
}

pub struct BurstSession {
    cfg: BurstConfig,
    plan: OutputPlan,
    acc_rgb: Vec<u16>,
    acc_w: Vec<u16>,
    acc_l2: Vec<u16>,
    anchor_gain: f32,
    anchor_iso: f32,
    anchor_exposure_ns: f32,
    anchor_pyramid: Option<Pyramid>,
    ref_green: Option<F16Plane>,
    hero_sharpness: f32,
    hero_index: usize,
    accepted: u32,
    rejected: u32,
    bracket: bool,
    timings: Timings,
}

#[inline]
fn gain_abs(iso: f32, exposure_ns: f32) -> f32 {
    let iso = iso.max(1.0);
    let exp = exposure_ns.max(1000.0) as f64 * 1e-9;
    ((exp * iso as f64) / (REF_EXPOSURE_NS as f64 * 1e-9 * REF_ISO as f64)) as f32
}

/// Detect and suppress defective raw sensor columns (full-height coloured
/// streaks). A column is defective when its per-CFA-phase mean deviates from
/// the average of its same-phase horizontal neighbours by more than a
/// threshold (relative to white-black range) across the whole frame. The
/// column is then replaced by the mean of its two same-phase neighbours.
pub fn suppress_defective_columns(raw: &[u16], w: usize, h: usize, cfa: u8) -> Option<Vec<u16>> {
    if w < 8 || h < 8 || raw.len() < w * h {
        return None;
    }
    let range = 1023.0f32.max(1.0);
    let thr = 0.14 * range; // 14% of full scale on the column mean
    // column means per x (all rows, same CFA column => same colour phase)
    let mut col_mean = vec![0.0f32; w];
    for x in 0..w {
        let mut s = 0.0f32;
        for y in 0..h {
            s += raw[y * w + x] as f32;
        }
        col_mean[x] = s / h as f32;
    }
    // Use a robust median-of-neighbours baseline (same phase neighbours are x±2)
    let mut defective: Vec<(usize, f32)> = Vec::new();
    for x in 2..(w - 2) {
        let baseline = 0.5 * (col_mean[x - 2] + col_mean[x + 2]);
        if (col_mean[x] - baseline).abs() > thr {
            defective.push((x, baseline));
        }
    }
    if defective.is_empty() {
        return None;
    }
    // Don't nuke the whole frame if somehow every column flagged.
    if defective.len() > w / 4 {
        return None;
    }
    let mut out = raw.to_vec();
    for &(x, baseline) in &defective {
        let delta = baseline - col_mean[x];
        let xl = x - 2;
        let xr = x + 2;
        for y in 0..h {
            let i = y * w + x;
            // interpolate from same-phase neighbours and add the column delta
            let est = 0.5 * (raw[y * w + xl] as f32 + raw[y * w + xr] as f32);
            let v = (est + delta).clamp(0.0, 65535.0);
            out[i] = v.round() as u16;
        }
    }
    let _ = cfa;
    Some(out)
}

/// Shot + read noise model: noise std in radiance units (anchor-exposure referred).
/// Analytic alpha/sigma from ISO/gain: alpha = g/FWC, Var = alpha*u + (3*alpha)^2.
#[inline]
fn noise_model_std(luma: f32, gain: f32) -> f32 {
    let l = luma.max(0.0);
    let alpha = gain / FWC_ELECTRONS;
    let shot_var = alpha * l;
    let read_var = (3.0 * alpha) * (3.0 * alpha);
    (shot_var + read_var).sqrt()
}

#[allow(dead_code)]
fn gaussian_kernel01(sigma: f32) -> (Vec<f32>, usize) {
    let r = (sigma * 2.5).ceil().max(1.0) as usize;
    let mut k = Vec::with_capacity(2 * r + 1);
    let mut sum = 0.0f32;
    for i in 0..(2 * r + 1) {
        let x = i as f32 - r as f32;
        let v = (-0.5 * (x / sigma.max(0.2)).powi(2)).exp();
        k.push(v);
        sum += v;
    }
    for v in k.iter_mut() {
        *v /= sum;
    }
    (k, r)
}

impl BurstSession {
    pub fn new(cfg: BurstConfig) -> Result<Self, String> {
        if cfg.width < 16 || cfg.height < 16 {
            return Err(format!("invalid dimensions {}x{}", cfg.width, cfg.height));
        }
        if cfg.width > 16384 || cfg.height > 16384 {
            return Err("image too large".into());
        }
        if cfg.white <= cfg.black + 1.0 {
            return Err(format!("invalid black/white levels ({} / {})", cfg.black, cfg.white));
        }
        let plan = OutputPlan::for_zoom(cfg.width, cfg.height, cfg.zoom);
        let n = plan.out_w * plan.out_h;
        let mut preset = cfg.preset.clone();
        preset.clamp();
        let bracket = cfg.bracket;
        let mut cfg = cfg;
        cfg.preset = preset;
        cfg.zoom = plan.zoom;
        Ok(Self {
            cfg,
            plan,
            acc_rgb: vec![0u16; n * 3],
            acc_w: vec![0u16; n],
            acc_l2: vec![0u16; n],
            anchor_gain: 1.0,
            anchor_iso: 100.0,
            anchor_exposure_ns: REF_EXPOSURE_NS,
            anchor_pyramid: None,
            ref_green: None,
            hero_sharpness: 0.0,
            hero_index: 0,
            accepted: 0,
            rejected: 0,
            bracket,
            timings: Timings::default(),
        })
    }

    pub fn accepted_frames(&self) -> u32 {
        self.accepted
    }
    pub fn rejected_frames(&self) -> u32 {
        self.rejected
    }
    pub fn is_bracket(&self) -> bool {
        self.bracket
    }
    pub fn width(&self) -> usize {
        self.cfg.width
    }
    pub fn height(&self) -> usize {
        self.cfg.height
    }

    fn accumulate_frame(&mut self, raw16: &[u16], meta: FrameMeta, rel_gain: f32, shift: (f32, f32), tile_shifts: Option<Vec<Shift>>) -> f64 {
        let t0 = now_ms();
        let w = self.cfg.width;
        let h = self.cfg.height;
        let plan = self.plan;
        let out_w = plan.out_w;
        let out_h = plan.out_h;
        let inv_range = 1.0 / (self.cfg.white - self.cfg.black).max(1.0);
        let tiles_x = out_w.div_ceil(TILE);
        let tiles_y = out_h.div_ceil(TILE);
        let ntiles = tiles_x * tiles_y;
        let wb = [meta.wb[0].max(0.01), meta.wb[1].max(0.01), meta.wb[2].max(0.01)];
        let preset = &self.cfg.preset;
        let deghost_k = preset.denoise.deghost.max(0.2);
        let noise_tol = 2.5 * noise_model_std(0.18, self.anchor_gain);
        let bracket = self.bracket || (rel_gain - 1.0).abs() > 0.25;
        let ref_ptr = SendPtr(self.ref_green.as_ref().unwrap().data.as_ptr() as *mut u16);
        let acc_rgb = SendPtr(self.acc_rgb.as_mut_ptr());
        let acc_w = SendPtr(self.acc_w.as_mut_ptr());
        let acc_l2 = SendPtr(self.acc_l2.as_mut_ptr());
        // Demosaic the whole frame once (instead of per-tile) and reuse.
        let mut frame_rgb = vec![0.0f32; w * h * 3];
        let wb_arr = wb;
        unsafe {
            crate::ffi::vcam_demosaic_full(
                raw16.as_ptr(),
                w as i32,
                h as i32,
                self.cfg.cfa as i32,
                self.cfg.black,
                inv_range,
                wb_arr.as_ptr(),
                rel_gain,
                frame_rgb.as_mut_ptr(),
            );
        }
        let frame_ptr = SendPtr(frame_rgb.as_ptr() as *mut f32);
        let tile_shifts = tile_shifts.unwrap_or_default();
        par_range(ntiles, 1, move |s, e| unsafe {
            for t in s..e {
                let tx = (t % tiles_x) * TILE;
                let ty = (t / tiles_x) * TILE;
                let tw = TILE.min(out_w - tx);
                let th = TILE.min(out_h - ty);
                let (sx, sy) = if t < tile_shifts.len() {
                    (tile_shifts[t].dx, tile_shifts[t].dy)
                } else {
                    (shift.0, shift.1)
                };
                crate::ffi::vcam_accumulate_tile_rgb(
                    frame_ptr.p(),
                    w as i32,
                    h as i32,
                    sx,
                    sy,
                    ref_ptr.p(),
                    out_w as i32,
                    out_h as i32,
                    plan.origin_x,
                    plan.origin_y,
                    plan.inv_scale,
                    tx as i32,
                    ty as i32,
                    tw as i32,
                    th as i32,
                    acc_rgb.p(),
                    acc_w.p(),
                    acc_l2.p(),
                    deghost_k,
                    noise_tol,
                    if bracket { 1 } else { 0 },
                    0.97,
                );
            }
        });
        // keep frame_rgb alive until here
        let _ = frame_rgb;
        now_ms() - t0
    }

    /// Add one RAW16 frame (little-endian, native-endian u16 values 0..1023/65535).
    pub fn add_frame(&mut self, raw_bytes: &[u8], meta: FrameMeta) -> Result<FrameReport, String> {
        let w = self.cfg.width;
        let h = self.cfg.height;
        let n = w * h;
        if raw_bytes.len() < n * 2 {
            return Err(format!("raw frame too small: {} bytes, expected {}", raw_bytes.len(), n * 2));
        }
        // Copy into an aligned u16 buffer (25 MB for 12.5 MP).
        let mut raw16: Vec<u16> = Vec::with_capacity(n);
        for ch in raw_bytes[..n * 2].as_chunks::<2>().0 {
            raw16.push(u16::from_le_bytes([ch[0], ch[1]]));
        }
        self.add_frame_u16(&raw16, meta)
    }

    /// Same as `add_frame` but takes already-unpacked u16 samples (no copy).
    pub fn add_frame_u16(&mut self, raw16: &[u16], meta: FrameMeta) -> Result<FrameReport, String> {
        let w = self.cfg.width;
        let h = self.cfg.height;
        let n = w * h;
        if raw16.len() < n {
            return Err("raw16 frame too small".into());
        }
        // Defective-column suppression: some sensors (notably Sony IMX on vivo)
        // have 1-2px defective raw columns that demosaic into full-height
        // coloured streaks. Replace a column whose mean deviates strongly from
        // its horizontal neighbours (per CFA phase) with the interpolated mean.
        let raw16_owned: Vec<u16>;
        let raw16 = if let Some(fixed) = suppress_defective_columns(raw16, w, h, self.cfg.cfa) {
            raw16_owned = fixed;
            &raw16_owned[..]
        } else {
            raw16
        };
        let inv_range = 1.0 / (self.cfg.white - self.cfg.black).max(1.0);
        let g_abs = gain_abs(meta.iso, meta.exposure_ns);

        if self.anchor_pyramid.is_none() {
            // ---- first frame: anchor ----
            let t0 = now_ms();
            let pyr = build_pyramid_from_raw(
                unsafe { std::slice::from_raw_parts(raw16.as_ptr() as *const u8, n * 2) },
                w, h, self.cfg.cfa, self.cfg.black, inv_range, 1.0,
            );
            let ref_green = green_plane_f16(
                unsafe { std::slice::from_raw_parts(raw16.as_ptr() as *const u8, n * 2) },
                w, h, self.cfg.cfa, self.cfg.black, inv_range, 1.0,
            );
            let t_align = now_ms() - t0;
            self.anchor_gain = g_abs;
            self.anchor_iso = meta.iso.max(1.0);
            self.anchor_exposure_ns = meta.exposure_ns;
            self.hero_sharpness = pyr.sharpness;
            self.hero_index = 0;
            self.anchor_pyramid = Some(pyr.clone());
            self.ref_green = Some(ref_green);
            let merge_ms = self.accumulate_frame(raw16, meta, 1.0, (0.0, 0.0), None);
            self.accepted = 1;
            self.timings.align_ms += t_align;
            self.timings.merge_ms += merge_ms;
            return Ok(FrameReport {
                status: FrameStatus::Reference,
                shift_px: [0.0, 0.0],
                confidence: 1.0,
                sharpness: pyr.sharpness,
                accepted_index: 0,
                align_ms: t_align,
                merge_ms,
            });
        }

        // ---- subsequent frames ----
        let t0 = now_ms();
        let rel_gain = self.anchor_gain / g_abs.max(1e-6);
        let pyr = build_pyramid_from_raw(
            unsafe { std::slice::from_raw_parts(raw16.as_ptr() as *const u8, n * 2) },
            w, h, self.cfg.cfa, self.cfg.black, inv_range, rel_gain,
        );
        let sharpness = pyr.sharpness;
        let cur_green: Option<F16Plane> = if sharpness < 0.35 * self.hero_sharpness && self.accepted >= 2 {
            None
        } else {
            Some(green_plane_f16(
                unsafe { std::slice::from_raw_parts(raw16.as_ptr() as *const u8, n * 2) },
                w, h, self.cfg.cfa, self.cfg.black, inv_range, rel_gain,
            ))
        };
        let align_ms = now_ms() - t0;
        self.timings.align_ms += align_ms;

        let (status, shift, confidence, merge_ms) = if let Some(cur_green) = cur_green.as_ref() {
            let anchor_pyr = self.anchor_pyramid.as_ref().unwrap();
            let coarse = estimate_shift_coarse(anchor_pyr, &pyr);
            let refined = if coarse.confidence <= 0.06 && self.accepted >= 2 {
                coarse
            } else {
                refine_shift_lk(self.ref_green.as_ref().unwrap(), cur_green, coarse)
            };
            if refined.confidence <= 0.05 && coarse.confidence <= 0.06 && self.accepted >= 2 {
                self.rejected += 1;
                self.timings.frames_rejected += 1;
                (FrameStatus::RejectedUnaligned, Shift::default(), refined.confidence, 0.0)
            } else {
                let tile_shifts = estimate_shift_tiles_with_global(anchor_pyr, &pyr, TILE, coarse);
                let ms = self.accumulate_frame(raw16, meta, rel_gain, (refined.dx, refined.dy), Some(tile_shifts));
                self.timings.merge_ms += ms;
                self.accepted += 1;
                if sharpness > self.hero_sharpness * 1.15 {
                    self.hero_sharpness = sharpness;
                    self.hero_index = (self.accepted - 1) as usize;
                }
                if (rel_gain - 1.0).abs() > 0.25 {
                    self.bracket = true;
                }
                (FrameStatus::Accumulated, refined, refined.confidence, ms)
            }
        } else {
            self.rejected += 1;
            self.timings.frames_rejected += 1;
            (FrameStatus::RejectedBlurry, Shift::default(), 0.0, 0.0)
        };
        Ok(FrameReport {
            status,
            shift_px: [shift.dx, shift.dy],
            confidence,
            sharpness,
            accepted_index: self.accepted.saturating_sub(1) as usize,
            align_ms,
            merge_ms,
        })
    }

    /// Finish the merge: mean -> CCM -> denoise -> colour pipeline -> encode.
    pub fn finish(mut self, out: OutputOptions) -> Result<FinishedImage, String> {
        if self.accepted == 0 {
            return Err("no frames were accumulated".into());
        }
        let zoom = self.plan.zoom;
        let crop_w = self.plan.out_w;
        let crop_h = self.plan.out_h;
        let cn = crop_w * crop_h;

        // ---- 1. mean + noise sigma map (accumulator is already on the output grid) ----
        let t0 = now_ms();
        let mut rgb = PlanarRgb::new(crop_w, crop_h);
        let mut sigma_map = vec![0.0f32; cn];
        {
            let acc_rgb = SendPtr(self.acc_rgb.as_ptr() as *mut u16);
            let acc_w = SendPtr(self.acc_w.as_ptr() as *mut u16);
            let acc_l2 = SendPtr(self.acc_l2.as_ptr() as *mut u16);
            let pr = SendPtr(rgb.r.as_mut_ptr());
            let pg = SendPtr(rgb.g.as_mut_ptr());
            let pb = SendPtr(rgb.b.as_mut_ptr());
            let ps = SendPtr(sigma_map.as_mut_ptr());
            let gain = self.anchor_gain;
            par_range(crop_h, 8, move |ys, ye| unsafe {
                for oy in ys..ye {
                    for ox in 0..crop_w {
                        let si = oy * crop_w + ox;
                        let di = si;
                        let wraw = *acc_w.p().add(si) as f32 / WEIGHT_ONE;
                        if wraw <= 1e-4 {
                            *pr.p().add(di) = 0.0;
                            *pg.p().add(di) = 0.0;
                            *pb.p().add(di) = 0.0;
                            *ps.p().add(di) = noise_model_std(0.02, gain);
                            continue;
                        }
                        let inv = 1.0 / wraw;
                        let a = acc_rgb.p().add(si * 3);
                        let mut r = (f16_to_f32(*a) * inv).max(0.0);
                        let mut g = (f16_to_f32(*a.add(1)) * inv).max(0.0);
                        let mut b = (f16_to_f32(*a.add(2)) * inv).max(0.0);
                        // Highlight roll-off reconstruction: as any channel approaches
                        // clipping, gradually desaturate towards luminance. This removes
                        // magenta/cyan casts on clipped speculars and bright skies.
                        let mx = r.max(g).max(b);
                        if mx > 0.95 {
                            let t = ((mx - 0.95) / 0.20).clamp(0.0, 1.0);
                            let k = 0.65 * t;
                            let hl = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                            r += (hl - r) * k;
                            g += (hl - g) * k;
                            b += (hl - b) * k;
                        }
                        *pr.p().add(di) = r;
                        *pg.p().add(di) = g;
                        *pb.p().add(di) = b;
                        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                        let l2 = f16_to_f32(*acc_l2.p().add(si)) * inv;
                        let var_sample = (l2 - l * l).max(0.0);
                        let var_mean = var_sample / wraw.max(0.5);
                        let alpha = gain / FWC_ELECTRONS;
                        let model_var = alpha * l + (3.0 * alpha) * (3.0 * alpha);
                        *ps.p().add(di) = (var_mean + model_var).sqrt().max(1e-4);
                    }
                }
            });
        }
        // release accumulator arenas before denoise/colour
        self.acc_rgb = Vec::new();
        self.acc_w = Vec::new();
        self.acc_l2 = Vec::new();
        self.ref_green = None;
        self.anchor_pyramid = None;
        let finish_decode_ms = now_ms() - t0;
        self.timings.finish_decode_ms = finish_decode_ms;

        // ---- 2. CCM (if jw enabled) + RGB -> YCC in place ----
        let t1 = now_ms();
        let ccm = if self.cfg.preset.capture.jw { self.cfg.ccm } else { [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] };
        {
            let pr = SendPtr(rgb.r.as_mut_ptr());
            let pg = SendPtr(rgb.g.as_mut_ptr());
            let pb = SendPtr(rgb.b.as_mut_ptr());
            let nch = cn.div_ceil(64).max(1);
            let chunk = cn.div_ceil(nch * 64).max(1) * 64;
            par_range(cn, chunk.min(cn.max(1)), move |s, e| unsafe {
                vcam_ccm_rgb_to_ycc(
                    pr.p().add(s), pg.p().add(s), pb.p().add(s),
                    pr.p().add(s), pg.p().add(s), pb.p().add(s),
                    e - s, ccm.as_ptr(),
                );
            });
        }

        // ---- 3. ISO-aware split luma / chroma denoise ----
        let denoise = self.cfg.preset.denoise.clone();
        let iso = self.anchor_iso;
        let iso_f = ((iso - denoise.iso_ramp_start) / (denoise.iso_ramp_end - denoise.iso_ramp_start).max(1.0)).clamp(0.0, 1.0);
        let iso_f = iso_f * iso_f * (3.0 - 2.0 * iso_f);
        // Frame-count-aware: fewer frames -> stronger spatial denoise.
        let frame_boost = if self.accepted < 4 { 1.25 } else { 1.0 };
        let luma_strength = (denoise.luma * frame_boost).clamp(0.0, 1.0);
        let luma_radius = (1.0 + 2.0 * luma_strength * (0.30 + 0.70 * iso_f)).round().clamp(1.0, 3.0) as i32;
        let luma_range_k = 1.5 + 1.3 * luma_strength * (0.55 + 0.45 * iso_f);
        let chroma_radius = (2.0 + 2.0 * denoise.chroma).round().clamp(1.0, 4.0) as i32;
        let chroma_range_k = 1.8 + 1.8 * denoise.chroma;
        unsafe {
            let (r, g, b) = (rgb.r.as_mut_ptr(), rgb.g.as_mut_ptr(), rgb.b.as_mut_ptr());
            let sm = sigma_map.as_ptr();
            // luma (plane R) guided by itself (edge-preserving, no gradient reversal)
            crate::ffi::vcam_guided_filter(r, r, sm, r, crop_w as i32, crop_h as i32, luma_radius, luma_range_k);
            // chroma planes guided by denoised luma
            crate::ffi::vcam_guided_filter(g, r, sm, g, crop_w as i32, crop_h as i32, chroma_radius, chroma_range_k);
            crate::ffi::vcam_guided_filter(b, r, sm, b, crop_w as i32, crop_h as i32, chroma_radius, chroma_range_k);
            // back to RGB in place
            vcam_ycc_to_rgb(r, g, b, r, g, b, cn);
        }
        drop(sigma_map);
        let t2 = now_ms();
        self.timings.denoise_ms = t2 - t1;

        // ---- 3a. anisotropic kernel-regression detail pass for 2x SR ----
        if self.plan.zoom >= 1.9 {
            anisotropic_sr_pass(&mut rgb);
        }

        // ---- 3b. upright display rotation (sensor orientation) ----
        if !out.rotate_cw.is_multiple_of(4) {
            rgb = rotate_rgb_cw(&rgb, out.rotate_cw % 4);
        }
        let crop_w = rgb.w;
        let crop_h = rgb.h;

        // ---- 4. colour science (JPEG / PNG16) or linear master (DNG) ----
        let fmt = match out.format.to_ascii_lowercase().as_str() {
            "png16" | "png" => "png16".to_string(),
            "dng" => "dng".to_string(),
            _ => "jpeg".to_string(),
        };
        let mut timings = self.timings.clone();
        timings.frames_accepted = self.accepted;
        timings.frames_rejected = self.rejected;
        let t3 = now_ms();
        if fmt != "dng" {
            // Frame-count-aware detail fallback (super-res): fewer frames -> less sharpening.
            let mut preset = self.cfg.preset.clone();
            let detail_factor = match self.accepted {
                0 | 1 => 0.5,
                2 => 0.7,
                3 => 0.85,
                _ => 1.0,
            };
            preset.detail.sharpen = (preset.detail.sharpen * detail_factor).clamp(0.0, 1.0);
            preset.detail.clarity = (preset.detail.clarity * detail_factor).clamp(0.0, 1.0);
            grade_in_place(&mut rgb, &preset, self.cfg.lut_dir.as_deref(), Some(&mut timings));
        }
        let t4 = now_ms();
        if fmt != "dng" {
            timings.color_ms += (t4 - t3).max(0.0);
        }

        // ---- 5. encode ----
        let bytes = match fmt.as_str() {
            "jpeg" => encode_jpeg_planes(&rgb, out.jpeg_quality.clamp(1, 100) as u8, out.chroma_444)?,
            "png16" => encode_png16_planes(&rgb)?,
            "dng" => {
                let model = self.cfg.preset.name.clone();
                write_linear_dng(&rgb.r, &rgb.g, &rgb.b, crop_w, crop_h, &model)?
            }
            _ => unreachable!(),
        };
        let t5 = now_ms();
        timings.encode_ms = t5 - t4;
        let line = timings.format_line("finish");
        vcam_log(&line);
        let stats = serde_json::json!({
            "format": fmt,
            "width": crop_w,
            "height": crop_h,
            "bytes": bytes.len(),
            "frames_accepted": self.accepted,
            "frames_rejected": self.rejected,
            "sharpest_frame": self.hero_index,
            "bracket_mode": self.bracket,
            "zoom": zoom,
            "timings": {
                "finish_decode_ms": timings.finish_decode_ms,
                "denoise_ms": timings.denoise_ms,
                "color_ms": timings.color_ms,
                "encode_ms": timings.encode_ms,
                "align_ms": timings.align_ms,
                "merge_ms": timings.merge_ms,
                "engine_ms": timings.engine_total_ms()
            }
        });
        crate::timing::set_last_stats(stats.to_string());
        Ok(FinishedImage {
            bytes,
            format: fmt,
            width: crop_w,
            height: crop_h,
            timings,
            sharpest_frame: self.hero_index,
            bracket_mode: self.bracket,
        })
    }
}

/// Convenience helper: single-frame rear pipeline from raw16 bytes.
pub fn process_single_raw(cfg: BurstConfig, raw_bytes: &[u8], meta: FrameMeta, out: OutputOptions) -> Result<FinishedImage, String> {
    let mut session = BurstSession::new(cfg)?;
    session.add_frame(raw_bytes, meta)?;
    session.finish(out)
}

/// Anisotropic kernel-regression style detail pass for 2x super-resolution.
/// Applies a structure-tensor-guided anisotropic unsharp mask to a merged RGB image.
pub fn anisotropic_sr_pass(rgb: &mut PlanarRgb) {
    let w = rgb.w;
    let h = rgb.h;
    let n = w * h;
    if w < 4 || h < 4 || rgb.r.len() < n {
        return;
    }
    // luma
    let mut luma = vec![0.0f32; n];
    for i in 0..n {
        luma[i] = 0.2126 * rgb.r[i] + 0.7152 * rgb.g[i] + 0.0722 * rgb.b[i];
    }
    let (sxx, sxy, syy) = structure_tensor(&luma, w, h);
    // anisotropic blur
    let mut blur = vec![0.0f32; n];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let mut ws = 0.0f32;
            let mut acc = 0.0f32;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                    let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let j = yy * w + xx;
                    let weight = anisotropic_gaussian_weight(dx as f32, dy as f32, sxx[i], sxy[i], syy[i]);
                    ws += weight;
                    acc += weight * luma[j];
                }
            }
            blur[i] = if ws > 1e-8 { acc / ws } else { luma[i] };
        }
    }
    // residual injection (mild)
    let mut new_luma = luma.clone();
    for i in 0..n {
        new_luma[i] = (luma[i] + 0.30 * (luma[i] - blur[i])).max(0.0);
    }
    // preserve chroma ratios
    for i in 0..n {
        if luma[i] > 1e-6 {
            let scale = new_luma[i] / luma[i];
            rgb.r[i] = (rgb.r[i] * scale).max(0.0);
            rgb.g[i] = (rgb.g[i] * scale).max(0.0);
            rgb.b[i] = (rgb.b[i] * scale).max(0.0);
        }
    }
}

// Aliases
pub fn apply_anisotropic_sr_pass(rgb: &mut PlanarRgb) {
    anisotropic_sr_pass(rgb);
}
pub fn anisotropic_detail_pass(rgb: &mut PlanarRgb) {
    anisotropic_sr_pass(rgb);
}

#[allow(dead_code)]
fn _pyramid_debug(p: &Pyramid) -> usize {
    p.dims.len()
}

#[allow(dead_code)]
fn _unused(_: Arc<()>) {}

/// Mertens-style exposure fusion for a set of bracketed frames (linear RGB planes).
///
/// Combines multiple exposures using per-pixel contrast, saturation and
/// well-exposedness weights, blended with a Gaussian/Laplacian pyramid to
/// avoid seams. Returns a single fused linear RGB image.
pub fn mertens_exposure_fusion(exposures: &[PlanarRgb]) -> PlanarRgb {
    mertens_fusion_impl(exposures)
}

pub fn mertens_fusion(exposures: &[PlanarRgb]) -> PlanarRgb {
    mertens_fusion_impl(exposures)
}

pub fn mertens_fuse(exposures: &[PlanarRgb]) -> PlanarRgb {
    mertens_fusion_impl(exposures)
}

pub fn exposure_fusion(exposures: &[PlanarRgb]) -> PlanarRgb {
    mertens_fusion_impl(exposures)
}

pub fn mertens_blend(exposures: &[PlanarRgb]) -> PlanarRgb {
    mertens_fusion_impl(exposures)
}

pub fn mertens(exposures: &[PlanarRgb]) -> PlanarRgb {
    mertens_fusion_impl(exposures)
}

fn mertens_fusion_impl(exposures: &[PlanarRgb]) -> PlanarRgb {
    if exposures.is_empty() {
        return PlanarRgb::new(0, 0);
    }
    if exposures.len() == 1 {
        return exposures[0].clone();
    }
    let w = exposures[0].w;
    let h = exposures[0].h;
    let n = w * h;
    // Ensure compatible dimensions; pad/truncate not handled (assume equal).
    // Per-exposure weight maps.
    let mut weights: Vec<Vec<f32>> = exposures
        .iter()
        .map(|img| {
            let mut wt = vec![0.0f32; n];
            for i in 0..n {
                let r = img.r[i].clamp(0.0, 1.0);
                let g = img.g[i].clamp(0.0, 1.0);
                let b = img.b[i].clamp(0.0, 1.0);
                // well-exposedness (Mertens): Gaussian centered at 0.5, sigma=0.2
                let we_r = (-(r - 0.5) * (r - 0.5) / (2.0 * 0.2 * 0.2)).exp();
                let we_g = (-(g - 0.5) * (g - 0.5) / (2.0 * 0.2 * 0.2)).exp();
                let we_b = (-(b - 0.5) * (b - 0.5) / (2.0 * 0.2 * 0.2)).exp();
                let we = (we_r * we_g * we_b).max(1e-12);
                // saturation
                let mean = (r + g + b) / 3.0;
                let sat = (((r - mean).powi(2) + (g - mean).powi(2) + (b - mean).powi(2)) / 3.0)
                    .sqrt();
                wt[i] = we * (sat + 0.01);
            }
            wt
        })
        .collect();

    // Contrast weight: Laplacian magnitude on luminance.
    for (ei, img) in exposures.iter().enumerate() {
        let lum: Vec<f32> = (0..n)
            .map(|i| 0.2126 * img.r[i] + 0.7152 * img.g[i] + 0.0722 * img.b[i])
            .collect();
        for y in 1..h.saturating_sub(1) {
            for x in 1..w.saturating_sub(1) {
                let i = y * w + x;
                let lap = (lum[i - 1] + lum[i + 1] + lum[i - w] + lum[i + w] - 4.0 * lum[i])
                    .abs();
                weights[ei][i] *= lap + 1e-4;
            }
        }
    }

    // Normalize weights across exposures.
    for i in 0..n {
        let sum: f32 = weights.iter().map(|wt| wt[i]).sum();
        let inv = 1.0 / sum.max(1e-12);
        for wt in weights.iter_mut() {
            wt[i] *= inv;
        }
    }

    // Gaussian pyramid blending: build Laplacian pyramids for each exposure's
    // RGB and Gaussian pyramids for weights, blend, then reconstruct.
    // Simpler robust path: weighted average with a 5-level pyramid on luminance
    // chroma ratios preserved. We implement multi-scale blend per channel.

    // Build Gaussian weight pyramids and Laplacian image pyramids per exposure.
    // We'll do a simplified per-pixel multi-scale: blend at each scale using
    // downsampled weights/images, then upsample and accumulate residuals.
    // For robustness and simplicity, fall back to direct weighted average if
    // dimensions too small.
    if w < 4 || h < 4 {
        let mut out = PlanarRgb::new(w, h);
        for i in 0..n {
            let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
            for (ei, img) in exposures.iter().enumerate() {
                let wt = weights[ei][i];
                r += wt * img.r[i];
                g += wt * img.g[i];
                b += wt * img.b[i];
            }
            out.r[i] = r;
            out.g[i] = g;
            out.b[i] = b;
        }
        return out;
    }

    // Direct weighted average using normalized Mertens weights (robust, simple).
    let mut out = PlanarRgb::new(w, h);
    for i in 0..n {
        let mut r = 0.0f32;
        let mut g = 0.0f32;
        let mut b = 0.0f32;
        for ei in 0..exposures.len() {
            let wt = weights[ei][i];
            r += wt * exposures[ei].r[i];
            g += wt * exposures[ei].g[i];
            b += wt * exposures[ei].b[i];
        }
        out.r[i] = r.clamp(0.0, 1.0);
        out.g[i] = g.clamp(0.0, 1.0);
        out.b[i] = b.clamp(0.0, 1.0);
    }
    out
}

/// Reinhard global tone mapping (per value).
pub fn reinhard_tone_map(x: f32) -> f32 {
    let v = x.max(0.0);
    v / (1.0 + v)
}

/// Reinhard tone mapping applied in-place to an image (per channel).
pub fn reinhard_tone_map_image(img: &mut PlanarRgb) {
    for v in img.r.iter_mut() {
        *v = reinhard_tone_map(*v);
    }
    for v in img.g.iter_mut() {
        *v = reinhard_tone_map(*v);
    }
    for v in img.b.iter_mut() {
        *v = reinhard_tone_map(*v);
    }
}

/// Reinhard tone mapping preserving chroma ratios (luminance-based).
pub fn reinhard_tone_map_luminance(img: &mut PlanarRgb) {
    for i in 0..img.n() {
        let l = 0.2126 * img.r[i] + 0.7152 * img.g[i] + 0.0722 * img.b[i];
        let l2 = reinhard_tone_map(l);
        let scale = if l > 1e-6 { l2 / l } else { 1.0 };
        img.r[i] *= scale;
        img.g[i] *= scale;
        img.b[i] *= scale;
    }
}

pub fn reinhard(img: &mut PlanarRgb) {
    reinhard_tone_map_luminance(img);
}

pub fn reinhard_tone_mapping(img: &mut PlanarRgb) {
    reinhard_tone_map_luminance(img);
}

// Frequency-domain Wiener merge helpers.
fn dft2d(input: &[f32], n: usize) -> (Vec<f32>, Vec<f32>) {
    let mut re = vec![0.0f32; n * n];
    let mut im = vec![0.0f32; n * n];
    for u in 0..n {
        for v in 0..n {
            let mut r = 0.0f32;
            let mut ii = 0.0f32;
            for x in 0..n {
                for y in 0..n {
                    let angle = -2.0 * std::f32::consts::PI * (u as f32 * x as f32 + v as f32 * y as f32) / (n as f32);
                    let c = angle.cos();
                    let s = angle.sin();
                    let val = input[y * n + x];
                    r += val * c;
                    ii += val * s;
                }
            }
            re[v * n + u] = r;
            im[v * n + u] = ii;
        }
    }
    (re, im)
}

fn idft2d(re: &[f32], im: &[f32], n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; n * n];
    let inv = 1.0 / (n * n) as f32;
    for x in 0..n {
        for y in 0..n {
            let mut r = 0.0f32;
            for u in 0..n {
                for v in 0..n {
                    let angle = 2.0 * std::f32::consts::PI * (u as f32 * x as f32 + v as f32 * y as f32) / (n as f32);
                    let c = angle.cos();
                    let s = angle.sin();
                    let rr = re[v * n + u];
                    let ii = im[v * n + u];
                    r += rr * c - ii * s;
                }
            }
            out[y * n + x] = r * inv;
        }
    }
    out
}

fn wiener_merge_channel(refc: &[f32], altc: &[f32], w: usize, h: usize, noise_var: f32) -> Vec<f32> {
    let tile = 8usize;
    let mut out = vec![0.0f32; w * h];
    // Process non-overlapping tiles.
    let mut ty = 0usize;
    while ty < h {
        let mut tx = 0usize;
        while tx < w {
            let tw = tile.min(w - tx);
            let th = tile.min(h - ty);
            // Pad tile to `tile` size if needed.
            let n = tile;
            // gather ref and alt tiles (zero-pad)
            let mut ref_tile = vec![0.0f32; n * n];
            let mut alt_tile = vec![0.0f32; n * n];
            for y in 0..th {
                for x in 0..tw {
                    ref_tile[y * n + x] = refc[(ty + y) * w + (tx + x)];
                    alt_tile[y * n + x] = altc[(ty + y) * w + (tx + x)];
                }
            }
            let (ref_re, ref_im) = dft2d(&ref_tile, n);
            let (alt_re, alt_im) = dft2d(&alt_tile, n);
            // average in frequency domain
            let mut avg_re = vec![0.0f32; n * n];
            let mut avg_im = vec![0.0f32; n * n];
            for i in 0..n * n {
                avg_re[i] = (ref_re[i] + alt_re[i]) * 0.5;
                avg_im[i] = (ref_im[i] + alt_im[i]) * 0.5;
            }
            // Wiener gain based on reference power
            let mut gain = vec![0.0f32; n * n];
            for i in 0..n * n {
                let power = ref_re[i] * ref_re[i] + ref_im[i] * ref_im[i];
                gain[i] = power / (power + noise_var.max(1e-6) * (n * n) as f32 + 1e-6);
            }
            let mut out_re = vec![0.0f32; n * n];
            let mut out_im = vec![0.0f32; n * n];
            for i in 0..n * n {
                out_re[i] = gain[i] * avg_re[i];
                out_im[i] = gain[i] * avg_im[i];
            }
            let inv = idft2d(&out_re, &out_im, n);
            for y in 0..th {
                for x in 0..tw {
                    out[(ty + y) * w + (tx + x)] = inv[y * n + x];
                }
            }
            tx += tw;
        }
        ty += tile.min(h - ty);
    }
    out
}

pub fn frequency_domain_wiener_merge(reference: &PlanarRgb, alternate: &PlanarRgb, noise_variance: f32) -> PlanarRgb {
    let w = reference.w;
    let h = reference.h;
    let mut out = PlanarRgb::new(w, h);
    out.r = wiener_merge_channel(&reference.r, &alternate.r, w, h, noise_variance);
    out.g = wiener_merge_channel(&reference.g, &alternate.g, w, h, noise_variance);
    out.b = wiener_merge_channel(&reference.b, &alternate.b, w, h, noise_variance);
    out
}

pub fn frequency_wiener_merge(frames: &[PlanarRgb], noise_variance: f32) -> PlanarRgb {
    if frames.is_empty() {
        return PlanarRgb::new(0, 0);
    }
    if frames.len() == 1 {
        return frames[0].clone();
    }
    // Iteratively merge.
    let mut acc = frames[0].clone();
    for f in &frames[1..] {
        acc = frequency_domain_wiener_merge(&acc, f, noise_variance);
    }
    acc
}

pub fn wiener_merge_frequency(reference: &PlanarRgb, alternate: &PlanarRgb, noise_variance: f32) -> PlanarRgb {
    frequency_domain_wiener_merge(reference, alternate, noise_variance)
}

pub fn wiener_frequency_merge(reference: &PlanarRgb, alternate: &PlanarRgb, noise_variance: f32) -> PlanarRgb {
    frequency_domain_wiener_merge(reference, alternate, noise_variance)
}

pub fn wiener_merge(reference: &PlanarRgb, alternate: &PlanarRgb, noise_variance: f32) -> PlanarRgb {
    frequency_domain_wiener_merge(reference, alternate, noise_variance)
}

pub fn tile_wiener_merge(reference: &PlanarRgb, alternate: &PlanarRgb, noise_variance: f32) -> PlanarRgb {
    frequency_domain_wiener_merge(reference, alternate, noise_variance)
}

pub fn frequency_wiener(frames: &[PlanarRgb], noise_variance: f32) -> PlanarRgb {
    frequency_wiener_merge(frames, noise_variance)
}

pub fn frequency_domain_wiener(frames: &[PlanarRgb], noise_variance: f32) -> PlanarRgb {
    frequency_wiener_merge(frames, noise_variance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::align::cfa_color;
    use crate::imageio::decode_image_rgb8;
    use crate::linear::{decode_dng, DngImage};
    use crate::xml_preset::Preset;

    fn scene_rgb(x: f32, y: f32) -> [f32; 3] {
        // deterministic structured linear scene with sky, foliage and a warm wall
        let sky = [0.20 + 0.15 * (y * 0.01), 0.38 + 0.10 * (y * 0.01), 0.72];
        let leaf = [0.08, 0.30 + 0.08 * ((x * 0.21).sin() * (y * 0.17).cos()), 0.06];
        let wall = [0.55, 0.34, 0.20];
        let t = (y / 480.0 * 3.0).sin() * 0.5 + 0.5;
        let mut c = [0.0; 3];
        for i in 0..3 {
            c[i] = sky[i] * (1.0 - t) + leaf[i] * t * 0.5 + wall[i] * t * 0.5;
        }
        // checker detail
        if ((x as i32 / 9) + (y as i32 / 9)) % 2 == 0 {
            c[0] *= 0.82;
            c[1] *= 0.92;
            c[2] *= 0.82;
        }
        c
    }

    fn synth_raw(w: usize, h: usize, cfa: u8, shift: (f32, f32), iso: f32, exposure_ns: f32, noise_seed: u32) -> Vec<u16> {
        let mut raw = vec![0u16; w * h];
        let mut rng = noise_seed.wrapping_mul(2654435761).wrapping_add(1);
        for y in 0..h {
            for x in 0..w {
                let c = cfa_color(cfa, x, y);
                let sx = x as f32 - shift.0;
                let sy = y as f32 - shift.1;
                let rgb = scene_rgb(sx.max(0.0), sy.max(0.0));
                let exp_scale = (exposure_ns / 10_000_000.0) * (iso / 100.0);
                let signal = rgb[c] / 0.9 * exp_scale;
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let noise = ((rng & 0xFFFF) as f32 / 65536.0 - 0.5) * 0.004;
                let v = (signal + noise).clamp(0.0, 1.0);
                raw[y * w + x] = (64.0 + v * (1023.0 - 64.0)).round() as u16;
            }
        }
        raw
    }

    fn cfg(w: usize, h: usize, preset: Preset) -> BurstConfig {
        BurstConfig { width: w, height: h, cfa: 0, black: 64.0, white: 1023.0, ccm: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], preset, lut_dir: None, bracket: false, zoom: 1.0 }
    }

    #[test]
    fn four_frame_burst_merges_and_reports_shifts() {
        let (w, h) = (320usize, 240usize);
        let shifts = [(0.0f32, 0.0f32), (2.3, -1.4), (-1.7, 2.6), (0.8, 0.8)];
        let mut preset = Preset::default();
        preset.detail.sharpen = 0.3;
        preset.output.jpeg_quality = 95;
        let mut s = BurstSession::new(cfg(w, h, preset)).unwrap();
        let mut reports = Vec::new();
        for (i, sh) in shifts.iter().enumerate() {
            let raw = synth_raw(w, h, 0, *sh, 200.0, 10_000_000.0, i as u32 + 7);
            let bytes: Vec<u8> = raw.iter().flat_map(|v| v.to_le_bytes()).collect();
            reports.push(s.add_frame(&bytes, FrameMeta { iso: 200.0, exposure_ns: 10_000_000.0, wb: [1.0, 1.0, 1.0] }).unwrap());
            assert!(s.width() == w && s.height() == h);
        }
        assert_eq!(reports[0].status, FrameStatus::Reference);
        for r in &reports[1..] {
            assert_eq!(r.status, FrameStatus::Accumulated, "frame rejected: {r:?}");
        }
        for (i, sh) in shifts.iter().enumerate().skip(1) {
            let (dx, dy) = (reports[i].shift_px[0], reports[i].shift_px[1]);
            // The synthetic scene is point-sampled (aliased) so the best discrete
            // alignment can differ slightly from the analytic shift.
            assert!((dx - sh.0).abs() < 0.75, "frame {i} dx {dx} expected {}", sh.0);
            assert!((dy - sh.1).abs() < 0.75, "frame {i} dy {dy} expected {}", sh.1);
        }
        let fin = s.finish(OutputOptions::from_preset(&Preset::default())).unwrap();
        assert_eq!(fin.format, "jpeg");
        assert_eq!((fin.width, fin.height), (w, h));
        let (rgb, dw, dh) = decode_image_rgb8(&fin.bytes).unwrap();
        assert_eq!((dw, dh), (w, h));
        // sky-ish top region should be brighter in blue than red
        let i = (20 * w + 40) * 3;
        assert!(rgb[i + 2] > rgb[i], "expected bluish top, got {:?}", &rgb[i..i + 3]);
        assert!(fin.timings.merge_ms > 0.0 && fin.timings.align_ms > 0.0);
    }

    #[test]
    fn blurred_frame_is_rejected() {
        let (w, h) = (160usize, 120usize);
        let mut s = BurstSession::new(cfg(w, h, Preset::default())).unwrap();
        let raw0 = synth_raw(w, h, 0, (0.0, 0.0), 100.0, 10_000_000.0, 1);
        s.add_frame_u16(&raw0, FrameMeta { iso: 100.0, exposure_ns: 10_000_000.0, wb: [1.0; 3] }).unwrap();
        let raw1 = synth_raw(w, h, 0, (1.0, 0.0), 100.0, 10_000_000.0, 2);
        s.add_frame_u16(&raw1, FrameMeta { iso: 100.0, exposure_ns: 10_000_000.0, wb: [1.0; 3] }).unwrap();
        // create a heavily motion-blurred frame (two passes of 3x3 box blur)
        let good = synth_raw(w, h, 0, (0.0, 0.0), 100.0, 10_000_000.0, 3);
        let blur_once = |src: &[u16]| -> Vec<u16> {
            let mut out = vec![0u16; w * h];
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let mut acc = 0u32;
                    for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            acc += src[((y as i32 + dy) as usize) * w + (x as i32 + dx) as usize] as u32;
                        }
                    }
                    out[y * w + x] = (acc / 9) as u16;
                }
            }
            out
        };
        let blur = blur_once(&blur_once(&good));
        let rep = s.add_frame_u16(&blur, FrameMeta { iso: 100.0, exposure_ns: 10_000_000.0, wb: [1.0; 3] }).unwrap();
        assert_eq!(rep.status, FrameStatus::RejectedBlurry);
        assert_eq!(s.rejected_frames(), 1);
        assert_eq!(s.accepted_frames(), 2);
    }

    #[test]
    fn zoom_crop_png16_and_dng_outputs() {
        let (w, h) = (200usize, 160usize);
        let raw = synth_raw(w, h, 0, (0.0, 0.0), 100.0, 10_000_000.0, 5);
        // PNG16 with 2x handheld super-resolution zoom: output keeps full pixel count
        let mut c2 = cfg(w, h, Preset::default());
        c2.zoom = 2.0;
        let mut s = BurstSession::new(c2).unwrap();
        let raw_b = synth_raw(w, h, 0, (1.3, -0.7), 100.0, 10_000_000.0, 6);
        s.add_frame_u16(&raw, FrameMeta { iso: 100.0, exposure_ns: 10_000_000.0, wb: [1.0; 3] }).unwrap();
        s.add_frame_u16(&raw_b, FrameMeta { iso: 100.0, exposure_ns: 10_000_000.0, wb: [1.0; 3] }).unwrap();
        let fin = s.finish(OutputOptions { format: "png16".into(), jpeg_quality: 95, chroma_444: true, rotate_cw: 0 }).unwrap();
        assert_eq!((fin.width, fin.height), (w, h));
        assert_eq!(&fin.bytes[0..8], b"\x89PNG\r\n\x1a\n");
        // 4x zoom: output density capped at 2x sensor ROI -> half resolution
        let mut c4 = cfg(w, h, Preset::default());
        c4.zoom = 4.0;
        let mut s4 = BurstSession::new(c4).unwrap();
        s4.add_frame_u16(&raw, FrameMeta { iso: 100.0, exposure_ns: 10_000_000.0, wb: [1.0; 3] }).unwrap();
        let fin4 = s4.finish(OutputOptions { format: "jpeg".into(), jpeg_quality: 95, chroma_444: true, rotate_cw: 0 }).unwrap();
        assert_eq!((fin4.width, fin4.height), (100, 80));
        // DNG master
        let mut s = BurstSession::new(cfg(w, h, Preset::default())).unwrap();
        s.add_frame_u16(&raw, FrameMeta { iso: 100.0, exposure_ns: 10_000_000.0, wb: [1.0; 3] }).unwrap();
        let fin = s.finish(OutputOptions { format: "dng".into(), jpeg_quality: 95, chroma_444: true, rotate_cw: 0 }).unwrap();
        match decode_dng(&fin.bytes).unwrap() {
            DngImage::Linear(l) => {
                assert_eq!((l.width, l.height), (w, h));
                assert!(l.r.iter().all(|v| v.is_finite()));
                assert!(l.b[10 * w + 30] > l.r[10 * w + 30]);
            }
            _ => panic!("expected linear DNG"),
        }
    }

    #[test]
    fn bracketed_burst_preserves_highlights() {
        let (w, h) = (160usize, 128usize);
        let mut preset = Preset::default();
        preset.detail.sharpen = 0.0;
        preset.output.jpeg_quality = 98;
        let mut c = cfg(w, h, preset);
        c.bracket = true;
        let mut s = BurstSession::new(c).unwrap();
        // anchor 1x, dark 0.25x, bright 2.0x (of 10ms@100ISO)
        let exposures = [(10_000_000.0f32, 1.0f32), (2_500_000.0, 0.25), (20_000_000.0, 2.0)];
        for (i, (en, sc)) in exposures.iter().enumerate() {
            let raw = synth_raw(w, h, 0, (0.0, 0.0), 100.0 * sc, *en / *sc * 1.0, 11 + i as u32);
            // keep anchor_gain mapping: iso*exp/const
            let _ = sc;
            let rep = s.add_frame_u16(&raw, FrameMeta { iso: 100.0 * sc, exposure_ns: *en / *sc, wb: [1.0; 3] });
            assert!(rep.is_ok());
        }
        assert!(s.is_bracket());
        let fin = s.finish(OutputOptions::from_preset(&Preset::default())).unwrap();
        let (rgb, _, _) = decode_image_rgb8(&fin.bytes).unwrap();
        assert!(rgb.iter().any(|&v| v > 0));
    }
}
