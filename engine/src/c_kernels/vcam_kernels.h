/* vcam native imaging kernels (C / NEON).
 * All functions are thread-safe (no global mutable state) and use only
 * libc + optionally NEON intrinsics on aarch64/armv7.
 */
#ifndef VCAM_KERNELS_H
#define VCAM_KERNELS_H

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* CFA patterns (first row, then second row). */
enum {
    VCAM_CFA_RGGB = 0,
    VCAM_CFA_GRBG = 1,
    VCAM_CFA_GBRG = 2,
    VCAM_CFA_BGGR = 3
};

/* ---- half float helpers ---- */
uint16_t vcam_f32_to_f16(float x);
float vcam_f16_to_f32(uint16_t h);

/* ---- pyramid helpers ---- */
void vcam_downsample2_f32(const float *src, int sw, int sh, float *dst, int dw, int dh);

/* ---- alignment ---- */
float vcam_sad_rect_f32(const float *a, const float *b, int aw, int ah, int bw, int bh,
                        int dx, int dy, int x0, int y0, int tw, int th);
float vcam_robust_sad_rect_f32(const float *a, const float *b, int aw, int ah, int bw, int bh,
                               int dx, int dy, int x0, int y0, int tw, int th, float clip);

/* Lucas-Kanade sub-pixel refinement on full-res green luma planes (f16). */
int vcam_lk_refine_green(const uint16_t *ref_g, const uint16_t *cur_g, int w, int h,
                         float *shift_x, float *shift_y, int iterations, int stride,
                         float *out_inliers, float *out_rmse);

/* ---- streaming burst accumulate / handheld super-resolution ----
 * Output grid pixels (ox, oy) of size (out_w x out_h) map to anchor (RAW)
 * coordinates through the affine plan:
 *     anchor_x = origin_x + (ox + 0.5) * inv_scale - 0.5
 *     anchor_y = origin_y + (oy + 0.5) * inv_scale - 0.5
 *     frame_x  = anchor_x + shift_x,  frame_y = anchor_y + shift_y
 * For 1x zoom: out_w = raw_w, out_h = raw_h, inv_scale = 1, origin = 0.
 * For digital zoom Z with output density s (s = min(Z, 2)): each output pixel
 * samples the demosaiced frame at a distinct sub-pixel position; fusing many
 * frames with different LK shifts performs handheld multi-frame super
 * resolution inside the accumulator, with no extra memory.
 *
 * A tile of the incoming raw frame is demosaiced, bilinearly resampled at the
 * mapped position, weighted (deghost + exposure fusion) and accumulated into
 * f16 RGB + u16 weight + f16 luma^2 arenas of size out_w*out_h.
 */
void vcam_demosaic_accumulate_tile(
    const uint16_t *raw, int raw_w, int raw_h, int cfa,
    float black, float inv_range, const float wb[3], float rel_gain,
    float shift_x, float shift_y,
    const uint16_t *ref_g_f16,
    int out_w, int out_h, float origin_x, float origin_y, float inv_scale,
    int tile_x, int tile_y, int tile_w, int tile_h,
    uint16_t *acc_rgb_f16, uint16_t *acc_w_u16, uint16_t *acc_l2_f16,
    float deghost_k, float noise_tol,
    int bracket, float bracket_sigma, float clip_level);

/* ---- finish: colour conversion / denoise / detail ---- */
/* Applies CCM then converts interleaved RGB planes to Y, R-Y, B-Y planes in place
 * (r_out may alias r_in, etc.). */
void vcam_ccm_rgb_to_ycc(const float *r_in, const float *g_in, const float *b_in,
                         float *y_out, float *c1_out, float *c2_out,
                         size_t n, const float ccm[9]);
void vcam_ycc_to_rgb(const float *y_in, const float *c1_in, const float *c2_in,
                     float *r_out, float *g_out, float *b_out, size_t n);
void vcam_rgb_to_luma(const float *r, const float *g, const float *b, float *y, size_t n);

/* Edge-aware separable bilateral filter.
 * weight = 1 / (1 + (|guide_nb - guide_c| / range)^2)^2
 * range = range_k * (sigma_map ? sigma_map[i] : 1.0)                                */
void vcam_bilateral_h(const float *src, const float *guide, const float *sigma_map,
                      float *dst, int w, int h, int radius, float range_k);
void vcam_bilateral_v(const float *src, const float *guide, const float *sigma_map,
                      float *dst, int w, int h, int radius, float range_k);

/* Separable gaussian blur (kernel must have 2*radius+1 entries, normalized). */
void vcam_blur_h(const float *src, float *dst, int w, int h, const float *kernel, int radius);
void vcam_blur_v(const float *src, float *dst, int w, int h, const float *kernel, int radius);

/* O(1)-per-pixel running-sum box blur (edges clamped). Three alternating passes
 * approximate a Gaussian and are used for halation / clarity on 12.5MP frames. */
void vcam_box_blur_h(const float *src, float *dst, int w, int h, int radius);
void vcam_box_blur_v(const float *src, float *dst, int w, int h, int radius);

/* Edge-preserving guided filter (He et al.). guide is the edge guide; src is
 * the input to be filtered; sigma_map (optional) provides per-pixel residual
 * sigma so epsilon = (range_k * sigma)^2. Box-filter radius. */
void vcam_guided_filter(const float *src, const float *guide, const float *sigma_map,
                        float *dst, int w, int h, int radius, float range_k);

#ifdef __cplusplus
}
#endif
#endif /* VCAM_KERNELS_H */
