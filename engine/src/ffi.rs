//! FFI declarations for the C/NEON kernels (linked from build.rs via `cc`).
#![allow(dead_code)]

use std::os::raw::{c_float, c_int};

extern "C" {
    pub fn vcam_f32_to_f16(x: c_float) -> u16;
    pub fn vcam_f16_to_f32(h: u16) -> c_float;
    pub fn vcam_downsample2_f32(src: *const c_float, sw: c_int, sh: c_int, dst: *mut c_float, dw: c_int, dh: c_int);
    pub fn vcam_sad_rect_f32(
        a: *const c_float, b: *const c_float, aw: c_int, ah: c_int, bw: c_int, bh: c_int,
        dx: c_int, dy: c_int, x0: c_int, y0: c_int, tw: c_int, th: c_int,
    ) -> c_float;
    pub fn vcam_robust_sad_rect_f32(
        a: *const c_float, b: *const c_float, aw: c_int, ah: c_int, bw: c_int, bh: c_int,
        dx: c_int, dy: c_int, x0: c_int, y0: c_int, tw: c_int, th: c_int, clip: c_float,
    ) -> c_float;
    pub fn vcam_lk_refine_green(
        ref_g: *const u16, cur_g: *const u16, w: c_int, h: c_int,
        shift_x: *mut c_float, shift_y: *mut c_float, iterations: c_int, stride: c_int,
        out_inliers: *mut c_float, out_rmse: *mut c_float,
    ) -> c_int;
    #[allow(clippy::too_many_arguments)]
    pub fn vcam_demosaic_accumulate_tile(
        raw: *const u16, raw_w: c_int, raw_h: c_int, cfa: c_int,
        black: c_float, inv_range: c_float, wb: *const c_float, rel_gain: c_float,
        shift_x: c_float, shift_y: c_float, ref_g_f16: *const u16,
        out_w: c_int, out_h: c_int, origin_x: c_float, origin_y: c_float, inv_scale: c_float,
        tile_x: c_int, tile_y: c_int, tile_w: c_int, tile_h: c_int,
        acc_rgb_f16: *mut u16, acc_w_u16: *mut u16, acc_l2_f16: *mut u16,
        deghost_k: c_float, noise_tol: c_float, bracket: c_int, bracket_sigma: c_float, clip_level: c_float,
    );
    #[allow(clippy::too_many_arguments)]
    pub fn vcam_demosaic_full(
        raw: *const u16, raw_w: c_int, raw_h: c_int, cfa: c_int,
        black: c_float, inv_range: c_float, wb: *const c_float, rel_gain: c_float,
        rgb_out: *mut c_float,
    );
    #[allow(clippy::too_many_arguments)]
    pub fn vcam_accumulate_tile_rgb(
        frame_rgb: *const c_float, raw_w: c_int, raw_h: c_int,
        shift_x: c_float, shift_y: c_float, ref_g_f16: *const u16,
        out_w: c_int, out_h: c_int, origin_x: c_float, origin_y: c_float, inv_scale: c_float,
        tile_x: c_int, tile_y: c_int, tile_w: c_int, tile_h: c_int,
        acc_rgb_f16: *mut u16, acc_w_u16: *mut u16, acc_l2_f16: *mut u16,
        deghost_k: c_float, noise_tol: c_float, bracket: c_int, clip_level: c_float,
    );
    pub fn vcam_ccm_rgb_to_ycc(
        r_in: *const c_float, g_in: *const c_float, b_in: *const c_float,
        y_out: *mut c_float, c1_out: *mut c_float, c2_out: *mut c_float,
        n: usize, ccm: *const c_float,
    );
    pub fn vcam_ycc_to_rgb(
        y_in: *const c_float, c1_in: *const c_float, c2_in: *const c_float,
        r_out: *mut c_float, g_out: *mut c_float, b_out: *mut c_float, n: usize,
    );
    pub fn vcam_rgb_to_luma(r: *const c_float, g: *const c_float, b: *const c_float, y: *mut c_float, n: usize);
    pub fn vcam_bilateral_h(
        src: *const c_float, guide: *const c_float, sigma_map: *const c_float,
        dst: *mut c_float, w: c_int, h: c_int, radius: c_int, range_k: c_float,
    );
    pub fn vcam_bilateral_v(
        src: *const c_float, guide: *const c_float, sigma_map: *const c_float,
        dst: *mut c_float, w: c_int, h: c_int, radius: c_int, range_k: c_float,
    );
    pub fn vcam_blur_h(src: *const c_float, dst: *mut c_float, w: c_int, h: c_int, kernel: *const c_float, radius: c_int);
    pub fn vcam_blur_v(src: *const c_float, dst: *mut c_float, w: c_int, h: c_int, kernel: *const c_float, radius: c_int);
    pub fn vcam_box_blur_h(src: *const c_float, dst: *mut c_float, w: c_int, h: c_int, radius: c_int);
    pub fn vcam_box_blur_v(src: *const c_float, dst: *mut c_float, w: c_int, h: c_int, radius: c_int);
    pub fn vcam_guided_filter(src: *const c_float, guide: *const c_float, sigma_map: *const c_float,
                             dst: *mut c_float, w: c_int, h: c_int, radius: c_int, range_k: c_float);
}

/// RAII wrapper for f16 image planes.
#[derive(Clone)]
pub struct F16Plane {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u16>,
}

impl F16Plane {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, data: vec![0u16; w * h] }
    }
}
