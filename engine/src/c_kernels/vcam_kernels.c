/* vcam native imaging kernels (C / NEON). See vcam_kernels.h for contracts. */
#include "vcam_kernels.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

#if defined(__ARM_NEON) || defined(__ARM_NEON__)
#include <arm_neon.h>
#define VCAM_NEON 1
#else
#define VCAM_NEON 0
#endif

/* ------------------------------------------------------------------ */
/* half float helpers                                                  */
/* ------------------------------------------------------------------ */
uint16_t vcam_f32_to_f16(float x) {
    union { float f; uint32_t u; } v;
    v.f = x;
    uint32_t u = v.u;
    uint16_t sign = (uint16_t)((u >> 16) & 0x8000u);
    uint32_t abs = u & 0x7FFFFFFFu;
    if (abs > 0x7F800000u) return (uint16_t)(sign | 0x7E00u); /* NaN */
    if (abs >= 0x7F800000u) return (uint16_t)(sign | 0x7C00u); /* Inf */
    if (abs < 0x38800000u) {
        /* Subnormal or underflow. 2^-14 = 0x38800000 */
        if (abs < 0x33000000u) return sign; /* < 2^-25 -> zero */
        uint32_t mant = (abs & 0x007FFFFFu) | 0x00800000u;
        int shift = (int)(113u - ((abs >> 23) & 0xFFu)) + 1;
        uint32_t r = (mant + (1u << (shift - 1))) >> shift;
        return (uint16_t)(sign | r);
    }
    uint32_t exp = ((abs >> 23) & 0xFFu) - 127u + 15u;
    uint32_t mant = abs & 0x007FFFFFu;
    if (exp >= 31u) return (uint16_t)(sign | 0x7C00u);
    uint32_t r = mant + 0x00001000u;
    if (r & 0x00800000u) {
        r = 0;
        exp += 1u;
        if (exp >= 31u) return (uint16_t)(sign | 0x7C00u);
    }
    return (uint16_t)(sign | (exp << 10) | (r >> 13));
}

float vcam_f16_to_f32(uint16_t h) {
    uint32_t sign = ((uint32_t)(h & 0x8000u)) << 16;
    uint32_t exp = (h >> 10) & 0x1Fu;
    uint32_t mant = h & 0x03FFu;
    union { float f; uint32_t u; } v;
    if (exp == 0) {
        if (mant == 0) {
            v.u = sign;
        } else {
            /* subnormal */
            exp = 1;
            while ((mant & 0x0400u) == 0) { mant <<= 1; exp -= 1; }
            mant &= 0x03FFu;
            v.u = sign | ((exp + 127u - 15u) << 23) | (mant << 13);
        }
    } else if (exp == 31u) {
        v.u = sign | 0x7F800000u | (mant << 13);
    } else {
        v.u = sign | ((exp + 127u - 15u) << 23) | (mant << 13);
    }
    return v.f;
}

/* ------------------------------------------------------------------ */
/* pyramid / SAD                                                       */
/* ------------------------------------------------------------------ */
void vcam_downsample2_f32(const float *src, int sw, int sh, float *dst, int dw, int dh) {
    for (int y = 0; y < dh; y++) {
        int sy = y * 2;
        const float *r0 = src + (size_t)sy * sw;
        const float *r1 = src + (size_t)(sy + 1 < sh ? sy + 1 : sh - 1) * sw;
        float *d = dst + (size_t)y * dw;
        for (int x = 0; x < dw; x++) {
            int sx = x * 2;
            int sx1 = sx + 1 < sw ? sx + 1 : sw - 1;
            d[x] = 0.25f * (r0[sx] + r0[sx1] + r1[sx] + r1[sx1]);
        }
    }
}

float vcam_sad_rect_f32(const float *a, const float *b, int aw, int ah, int bw, int bh,
                        int dx, int dy, int x0, int y0, int tw, int th) {
    (void)ah; (void)bh;
    float sum = 0.0f;
    for (int y = 0; y < th; y++) {
        const float *pa = a + (size_t)(y0 + y) * aw + x0;
        const float *pb = b + (size_t)(y0 + y + dy) * bw + (x0 + dx);
        int x = 0;
#if VCAM_NEON
        float32x4_t vacc = vdupq_n_f32(0.0f);
        for (; x + 4 <= tw; x += 4) {
            float32x4_t va = vld1q_f32(pa + x);
            float32x4_t vb = vld1q_f32(pb + x);
            vacc = vaddq_f32(vacc, vabdq_f32(va, vb));
        }
        sum += vgetq_lane_f32(vacc, 0) + vgetq_lane_f32(vacc, 1) +
               vgetq_lane_f32(vacc, 2) + vgetq_lane_f32(vacc, 3);
#else
        float vacc = 0.0f;
        for (; x + 4 <= tw; x += 4) {
            vacc += fabsf(pa[x] - pb[x]) + fabsf(pa[x + 1] - pb[x + 1]) +
                    fabsf(pa[x + 2] - pb[x + 2]) + fabsf(pa[x + 3] - pb[x + 3]);
        }
        sum += vacc;
#endif
        for (; x < tw; x++) sum += fabsf(pa[x] - pb[x]);
    }
    return sum;
}

float vcam_robust_sad_rect_f32(const float *a, const float *b, int aw, int ah, int bw, int bh,
                               int dx, int dy, int x0, int y0, int tw, int th, float clip) {
    (void)ah; (void)bh;
    float sum = 0.0f;
    for (int y = 0; y < th; y++) {
        const float *pa = a + (size_t)(y0 + y) * aw + x0;
        const float *pb = b + (size_t)(y0 + y + dy) * bw + (x0 + dx);
        for (int x = 0; x < tw; x++) {
            float d = fabsf(pa[x] - pb[x]);
            sum += d < clip ? d : clip;
        }
    }
    return sum;
}

/* ------------------------------------------------------------------ */
/* Lucas-Kanade sub-pixel refinement                                   */
/* ------------------------------------------------------------------ */
static inline float bilinear_f16(const uint16_t *p, int w, int h, float u, float v) {
    if (u < 0.0f) u = 0.0f;
    if (v < 0.0f) v = 0.0f;
    if (u > (float)(w - 1)) u = (float)(w - 1);
    if (v > (float)(h - 1)) v = (float)(h - 1);
    int x0 = (int)u, y0 = (int)v;
    int x1 = x0 + 1 < w ? x0 + 1 : x0;
    int y1 = y0 + 1 < h ? y0 + 1 : y0;
    float fx = u - (float)x0, fy = v - (float)y0;
    const uint16_t *r0 = p + (size_t)y0 * w;
    const uint16_t *r1 = p + (size_t)y1 * w;
    float a = vcam_f16_to_f32(r0[x0]);
    float b = vcam_f16_to_f32(r0[x1]);
    float c = vcam_f16_to_f32(r1[x0]);
    float d = vcam_f16_to_f32(r1[x1]);
    float top = a + (b - a) * fx;
    float bot = c + (d - c) * fx;
    return top + (bot - top) * fy;
}

int vcam_lk_refine_green(const uint16_t *ref_g, const uint16_t *cur_g, int w, int h,
                         float *shift_x, float *shift_y, int iterations, int stride,
                         float *out_inliers, float *out_rmse) {
    if (stride < 1) stride = 1;
    float dx = *shift_x, dy = *shift_y;
    int margin = 16;
    int inliers = 0;
    float rmse = 0.0f;
    for (int it = 0; it < iterations; it++) {
        double h00 = 0, h01 = 0, h11 = 0, b0 = 0, b1 = 0, cnt = 0, sse = 0;
        for (int y = margin; y < h - margin; y += stride) {
            for (int x = margin; x < w - margin; x += stride) {
                float u = (float)x + dx, v = (float)y + dy;
                if (u < 2.0f || v < 2.0f || u > (float)(w - 3) || v > (float)(h - 3)) continue;
                float A = vcam_f16_to_f32(ref_g[(size_t)y * w + x]);
                float B = bilinear_f16(cur_g, w, h, u, v);
                float Bx = 0.5f * (bilinear_f16(cur_g, w, h, u + 1.0f, v) -
                                   bilinear_f16(cur_g, w, h, u - 1.0f, v));
                float By = 0.5f * (bilinear_f16(cur_g, w, h, u, v + 1.0f) -
                                   bilinear_f16(cur_g, w, h, u, v - 1.0f));
                float r = B - A;
                float g2 = Bx * Bx + By * By;
                if (g2 < 1e-7f) continue;
                float rw = 1.0f / (1.0f + (r * r) / (0.03f * 0.03f));
                h00 += rw * Bx * Bx; h01 += rw * Bx * By; h11 += rw * By * By;
                b0 += rw * Bx * r; b1 += rw * By * r;
                cnt += 1.0; sse += r * r;
            }
        }
        if (cnt < 64.0) break;
        double det = h00 * h11 - h01 * h01;
        if (det < 1e-12) break;
        float ddx = (float)((h11 * b0 - h01 * b1) / det);
        float ddy = (float)((-h01 * b0 + h00 * b1) / det);
        if (ddx > 2.0f) ddx = 2.0f;
        if (ddx < -2.0f) ddx = -2.0f;
        if (ddy > 2.0f) ddy = 2.0f;
        if (ddy < -2.0f) ddy = -2.0f;
        /* The residual is B(x+d) - A(x); we want B(x + d - delta) ~= A, so subtract. */
        dx -= ddx;
        dy -= ddy;
        inliers = (int)cnt;
        rmse = (float)sqrt(sse / cnt);
        if (fabsf(ddx) < 0.002f && fabsf(ddy) < 0.002f) break;
    }
    *shift_x = dx;
    *shift_y = dy;
    if (out_inliers) *out_inliers = (float)inliers;
    if (out_rmse) *out_rmse = rmse;
    return 0;
}

/* ------------------------------------------------------------------ */
/* Streaming burst accumulate (demosaic + sub-pixel warp + weights)    */
/* ------------------------------------------------------------------ */
static inline int cfa_color(int cfa, int x, int y) {
    int px = x & 1, py = y & 1;
    switch (cfa) {
        case VCAM_CFA_RGGB: return py == 0 ? (px == 0 ? 0 : 1) : (px == 0 ? 1 : 2);
        case VCAM_CFA_GRBG: return py == 0 ? (px == 0 ? 1 : 0) : (px == 0 ? 2 : 1);
        case VCAM_CFA_GBRG: return py == 0 ? (px == 0 ? 1 : 2) : (px == 0 ? 0 : 1);
        default:            return py == 0 ? (px == 0 ? 2 : 1) : (px == 0 ? 1 : 0);
    }
}

static inline float raw_lin_at(const uint16_t *raw, int rw, int rh, int cfa, int x, int y,
                               float black, float inv_range, const float wb[3], float rel_gain) {
    if (x < 0) x = 0; else if (x >= rw) x = rw - 1;
    if (y < 0) y = 0; else if (y >= rh) y = rh - 1;
    int c = cfa_color(cfa, x, y);
    float v = ((float)raw[(size_t)y * rw + x] - black) * inv_range;
    if (v < 0.0f) v = 0.0f;
    return v * wb[c] * rel_gain;
}

/* Edge-directed Hamilton-Adams green + colour-difference chroma demosaic on
 * a linearized raw patch. rgb must hold dw*dh*3 floats. */
static void demosaic_patch(const float *rp, int rpw, int dw, int dh, int gx0, int gy0, int cfa,
                           float *rgb) {
    int n = dw * dh;
    float *Gh = (float *)calloc((size_t)n, sizeof(float));
    float *Gv = (float *)calloc((size_t)n, sizeof(float));
    float *candH = (float *)calloc((size_t)n * 3, sizeof(float));
    float *candV = (float *)calloc((size_t)n * 3, sizeof(float));
    int *homH = (int *)calloc((size_t)n, sizeof(int));
    int *homV = (int *)calloc((size_t)n, sizeof(int));
    if (!Gh || !Gv || !candH || !candV || !homH || !homV) {
        free(Gh); free(Gv); free(candH); free(candV); free(homH); free(homV);
        /* Minimal fallback: leave zeros. */
        memset(rgb, 0, (size_t)n * 3 * sizeof(float));
        return;
    }

    /* Pass 1: directional green estimates + known colour sites. */
    for (int j = 0; j < dh; j++) {
        for (int i = 0; i < dw; i++) {
            int idx = j * dw + i;
            int p = (j + 2) * rpw + (i + 2);
            int gx = gx0 + i, gy = gy0 + j;
            int c = cfa_color(cfa, gx, gy);
            float C = rp[p];
            float gh, gv;
            if (c == 1) {
                gh = C; gv = C;
            } else {
                float W = rp[p - 1], E = rp[p + 1], N = rp[p - rpw], S = rp[p + rpw];
                float W2 = rp[p - 2], E2 = rp[p + 2], N2 = rp[p - 2 * rpw], S2 = rp[p + 2 * rpw];
                float corrH = 2.0f * C - W2 - E2;
                float corrV = 2.0f * C - N2 - S2;
                gh = 0.5f * (W + E) + 0.25f * corrH;
                gv = 0.5f * (N + S) + 0.25f * corrV;
                float gradH = fabsf(W - E) + fabsf(corrH);
                float gradV = fabsf(N - S) + fabsf(corrV);
                (void)gradH; (void)gradV;
                if (gh < 0.0f) gh = 0.0f;
                if (gv < 0.0f) gv = 0.0f;
            }
            Gh[idx] = gh;
            Gv[idx] = gv;

            /* known channels */
            if (c == 0) { /* red site */
                candH[idx * 3 + 0] = C;
                candV[idx * 3 + 0] = C;
            } else if (c == 2) { /* blue site */
                candH[idx * 3 + 2] = C;
                candV[idx * 3 + 2] = C;
            }
        }
    }

    /* green channels */
    for (int idx = 0; idx < n; idx++) {
        candH[idx * 3 + 1] = Gh[idx];
        candV[idx * 3 + 1] = Gv[idx];
    }

    /* Pass 2: chroma via colour-difference interpolation for both candidates. */
    for (int cand = 0; cand < 2; cand++) {
        float *Cand = (cand == 0) ? candH : candV;
        const float *Gc = (cand == 0) ? Gh : Gv;
        for (int j = 0; j < dh; j++) {
            for (int i = 0; i < dw; i++) {
                int idx = j * dw + i;
                int gx = gx0 + i, gy = gy0 + j;
                int c = cfa_color(cfa, gx, gy);
                float Gcenter = Gc[idx];
                for (int ch = 0; ch < 3; ch += 2) { /* 0=R, 2=B */
                    if (c == ch) continue; /* known */
                    float sum = 0.0f; int cnt = 0;
                    for (int dy = -1; dy <= 1; dy++) {
                        for (int dx = -1; dx <= 1; dx++) {
                            if (dx == 0 && dy == 0) continue;
                            int ni = i + dx, nj = j + dy;
                            if (ni < 0 || ni >= dw || nj < 0 || nj >= dh) continue;
                            int ngx = gx + dx, ngy = gy + dy;
                            if (cfa_color(cfa, ngx, ngy) != ch) continue;
                            int nidx = nj * dw + ni;
                            float gn = Gc[nidx];
                            float rawn = rp[(nj + 2) * rpw + (ni + 2)];
                            sum += rawn - gn;
                            cnt++;
                        }
                    }
                    if (cnt > 0) Cand[idx * 3 + ch] = Gcenter + sum / (float)cnt;
                    else Cand[idx * 3 + ch] = Gcenter;
                    if (Cand[idx * 3 + ch] < 0.0f) Cand[idx * 3 + ch] = 0.0f;
                }
            }
        }
    }

    /* Pass 3: homogeneity selection (AHD-style). */
    for (int j = 0; j < dh; j++) {
        for (int i = 0; i < dw; i++) {
            int idx = j * dw + i;
            if (i == 0 || i == dw - 1 || j == 0 || j == dh - 1) {
                homH[idx] = 0; homV[idx] = 0;
                continue;
            }
            /* distances */
            int left = idx - 1, right = idx + 1, up = idx - dw, down = idx + dw;
            float dLH = 0, dRH = 0, dUH = 0, dDH = 0;
            float dLV = 0, dRV = 0, dUV = 0, dDV = 0;
            for (int k = 0; k < 3; k++) {
                float a = candH[idx*3+k] - candH[left*3+k];
                dLH += a*a;
                a = candH[idx*3+k] - candH[right*3+k];
                dRH += a*a;
                a = candH[idx*3+k] - candH[up*3+k];
                dUH += a*a;
                a = candH[idx*3+k] - candH[down*3+k];
                dDH += a*a;

                a = candV[idx*3+k] - candV[left*3+k];
                dLV += a*a;
                a = candV[idx*3+k] - candV[right*3+k];
                dRV += a*a;
                a = candV[idx*3+k] - candV[up*3+k];
                dUV += a*a;
                a = candV[idx*3+k] - candV[down*3+k];
                dDV += a*a;
            }
            float epsH = (dLH > dRH ? dLH : dRH);
            float t = (dUH > dDH ? dUH : dDH);
            if (t < epsH) epsH = t;
            float epsV = (dLV > dRV ? dLV : dRV);
            t = (dUV > dDV ? dUV : dDV);
            if (t < epsV) epsV = t;

            int cH = 0, cV = 0;
            if (dLH <= epsH) cH++;
            if (dRH <= epsH) cH++;
            if (dUH <= epsH) cH++;
            if (dDH <= epsH) cH++;
            if (dLV <= epsV) cV++;
            if (dRV <= epsV) cV++;
            if (dUV <= epsV) cV++;
            if (dDV <= epsV) cV++;
            homH[idx] = cH;
            homV[idx] = cV;
        }
    }

    /* Sum over 3x3 and choose. */
    for (int j = 0; j < dh; j++) {
        for (int i = 0; i < dw; i++) {
            int idx = j * dw + i;
            int Hsum = 0, Vsum = 0;
            for (int dy = -1; dy <= 1; dy++) {
                for (int dx = -1; dx <= 1; dx++) {
                    int ni = i + dx, nj = j + dy;
                    if (ni < 0 || ni >= dw || nj < 0 || nj >= dh) continue;
                    int nidx = nj * dw + ni;
                    Hsum += homH[nidx];
                    Vsum += homV[nidx];
                }
            }
            if (Hsum > Vsum) {
                rgb[idx*3+0] = candH[idx*3+0];
                rgb[idx*3+1] = candH[idx*3+1];
                rgb[idx*3+2] = candH[idx*3+2];
            } else if (Vsum > Hsum) {
                rgb[idx*3+0] = candV[idx*3+0];
                rgb[idx*3+1] = candV[idx*3+1];
                rgb[idx*3+2] = candV[idx*3+2];
            } else {
                rgb[idx*3+0] = 0.5f * (candH[idx*3+0] + candV[idx*3+0]);
                rgb[idx*3+1] = 0.5f * (candH[idx*3+1] + candV[idx*3+1]);
                rgb[idx*3+2] = 0.5f * (candH[idx*3+2] + candV[idx*3+2]);
            }
            if (rgb[idx*3+0] < 0.0f) rgb[idx*3+0] = 0.0f;
            if (rgb[idx*3+1] < 0.0f) rgb[idx*3+1] = 0.0f;
            if (rgb[idx*3+2] < 0.0f) rgb[idx*3+2] = 0.0f;
        }
    }

    /* Proper 3x3 median chroma clamp: only isolated spikes. */
    {
        float *cr = (float *)malloc((size_t)n * sizeof(float));
        float *cb = (float *)malloc((size_t)n * sizeof(float));
        if (cr && cb) {
            for (int i = 0; i < n; i++) {
                cr[i] = rgb[i * 3 + 0] - rgb[i * 3 + 1];
                cb[i] = rgb[i * 3 + 2] - rgb[i * 3 + 1];
            }
            for (int plane = 0; plane < 2; plane++) {
                float *P = (plane == 0) ? cr : cb;
                for (int j = 0; j < dh; j++) {
                    for (int i = 0; i < dw; i++) {
                        int idx = j * dw + i;
                        float center = P[idx];
                        /* gather 3x3 */
                        /* 8 neighbours */
                        float nbrs[8];
                        int ni8 = 0;
                        int is_max = 1, is_min = 1;
                        for (int dy = -1; dy <= 1; dy++) {
                            for (int dx = -1; dx <= 1; dx++) {
                                if (dx == 0 && dy == 0) continue;
                                int xi = i + dx;
                                int yj = j + dy;
                                if (xi < 0) xi = 0;
                                if (xi >= dw) xi = dw - 1;
                                if (yj < 0) yj = 0;
                                if (yj >= dh) yj = dh - 1;
                                float v = P[yj * dw + xi];
                                nbrs[ni8++] = v;
                                if (v >= center) is_max = 0;
                                if (v <= center) is_min = 0;
                            }
                        }
                        /* median of 8 neighbours */
                        float sorted[8];
                        for (int k = 0; k < 8; k++) sorted[k] = nbrs[k];
                        for (int a = 1; a < 8; a++) {
                            float key = sorted[a];
                            int b = a - 1;
                            while (b >= 0 && sorted[b] > key) {
                                sorted[b + 1] = sorted[b];
                                b--;
                            }
                            sorted[b + 1] = key;
                        }
                        float med = 0.5f * (sorted[3] + sorted[4]);
                        /* robust scale from neighbours */
                        float sumsq = 0.0f;
                        for (int k = 0; k < 8; k++) {
                            float d = nbrs[k] - med;
                            sumsq += d * d;
                        }
                        float sigma = sqrtf(sumsq / 8.0f + 1e-12f);
                        float thr = 2.5f * sigma;
                        if (thr < 0.02f) thr = 0.02f;
                        /* only isolated spikes (strict local extremum) */
                        if ((is_max || is_min) && fabsf(center - med) > thr) {
                            float sgn = (center >= med) ? 1.0f : -1.0f;
                            P[idx] = med + sgn * thr;
                        }
                    }
                }
            }
            for (int i = 0; i < n; i++) {
                rgb[i * 3 + 0] = rgb[i * 3 + 1] + cr[i];
                rgb[i * 3 + 2] = rgb[i * 3 + 1] + cb[i];
                if (rgb[i * 3 + 0] < 0.0f) rgb[i * 3 + 0] = 0.0f;
                if (rgb[i * 3 + 2] < 0.0f) rgb[i * 3 + 2] = 0.0f;
            }
        }
        free(cr); free(cb);
    }

    free(Gh); free(Gv); free(candH); free(candV); free(homH); free(homV);
}


/* Demosaic an entire RAW frame into a full-resolution RGB buffer (w*h*3 floats).
 * Replaces per-tile demosaic so malloc/AHD runs once per frame instead of per tile. */
void vcam_demosaic_full(const uint16_t *raw, int raw_w, int raw_h, int cfa,
                        float black, float inv_range, const float wb[3], float rel_gain,
                        float *rgb_out) {
    if (raw_w <= 0 || raw_h <= 0 || !rgb_out) return;
    int dw = raw_w, dh = raw_h;
    int rpw = raw_w + 4, rph = raw_h + 4;
    int fox = -2, foy = -2;
    float *rp = (float *)malloc((size_t)rpw * rph * sizeof(float));
    if (!rp) { memset(rgb_out, 0, (size_t)dw * dh * 3 * sizeof(float)); return; }
    for (int j = 0; j < rph; j++) {
        int fy = foy + j;
        float *row = rp + (size_t)j * rpw;
        for (int i = 0; i < rpw; i++) {
            row[i] = raw_lin_at(raw, raw_w, raw_h, cfa, fox + i, fy, black, inv_range, wb, rel_gain);
        }
    }
    demosaic_patch(rp, rpw, dw, dh, 0, 0, cfa, rgb_out);
    free(rp);
}

void vcam_demosaic_accumulate_tile(
    const uint16_t *raw, int raw_w, int raw_h, int cfa,
    float black, float inv_range, const float wb[3], float rel_gain,
    float shift_x, float shift_y,
    const uint16_t *ref_g_f16,
    int out_w, int out_h, float origin_x, float origin_y, float inv_scale,
    int tile_x, int tile_y, int tile_w, int tile_h,
    uint16_t *acc_rgb_f16, uint16_t *acc_w_u16, uint16_t *acc_l2_f16,
    float deghost_k, float noise_tol,
    int bracket, float bracket_sigma, float clip_level) {
    if (tile_w <= 0 || tile_h <= 0) return;
    if (inv_scale <= 1e-6f) inv_scale = 1.0f;
    (void)bracket_sigma;

    /* Frame-coordinate span of this output tile. */
    float u_first = origin_x + ((float)tile_x + 0.5f) * inv_scale - 0.5f + shift_x;
    float u_last  = origin_x + ((float)(tile_x + tile_w - 1) + 0.5f) * inv_scale - 0.5f + shift_x;
    float v_first = origin_y + ((float)tile_y + 0.5f) * inv_scale - 0.5f + shift_y;
    float v_last  = origin_y + ((float)(tile_y + tile_h - 1) + 0.5f) * inv_scale - 0.5f + shift_y;

    /* RGB patch origin (frame coords). +2 indices so bilinear never runs off. */
    int ox0 = (int)floorf(u_first);
    int oy0 = (int)floorf(v_first);
    int dw = (int)floorf(u_last) - ox0 + 2;
    int dh = (int)floorf(v_last) - oy0 + 2;
    if (dw < 3) dw = 3;
    if (dh < 3) dh = 3;
    int rpw = dw + 4, rph = dh + 4;
    /* raw patch origin: demosaic pixel (0,0) needs raw at (ox0 +- 2) */
    int fox = ox0 - 2, foy = oy0 - 2;

    float *rp = (float *)malloc((size_t)rpw * rph * sizeof(float));
    float *rgb = (float *)malloc((size_t)dw * dh * 3 * sizeof(float));
    if (!rp || !rgb) { free(rp); free(rgb); return; }

    for (int j = 0; j < rph; j++) {
        int fy = foy + j;
        float *row = rp + (size_t)j * rpw;
        for (int i = 0; i < rpw; i++) {
            row[i] = raw_lin_at(raw, raw_w, raw_h, cfa, fox + i, fy, black, inv_range, wb, rel_gain);
        }
    }
    demosaic_patch(rp, rpw, dw, dh, ox0, oy0, cfa, rgb);
    free(rp);

    for (int j = 0; j < tile_h; j++) {
        int oy = tile_y + j;
        if (oy >= out_h) break;
        float anchor_y = origin_y + ((float)oy + 0.5f) * inv_scale - 0.5f;
        float fy = anchor_y + shift_y;
        float ly = fy - (float)oy0;
        int iy = (int)floorf(ly);
        float wy = ly - (float)iy;
        if (iy < 0) { iy = 0; wy = 0.0f; }
        if (iy > dh - 2) { iy = dh - 2; wy = 1.0f; }
        int ry = (int)lroundf(anchor_y);
        if (ry < 0) ry = 0; else if (ry >= raw_h) ry = raw_h - 1;
        const uint16_t *ref_row = ref_g_f16 + (size_t)ry * raw_w;

        for (int i = 0; i < tile_w; i++) {
            int ox = tile_x + i;
            if (ox >= out_w) break;
            float anchor_x = origin_x + ((float)ox + 0.5f) * inv_scale - 0.5f;
            float fx = anchor_x + shift_x;
            float lx = fx - (float)ox0;
            int ix = (int)floorf(lx);
            float ax = lx - (float)ix;
            if (ix < 0) { ix = 0; ax = 0.0f; }
            if (ix > dw - 2) { ix = dw - 2; ax = 1.0f; }
            if (ax < 0.0f) ax = 0.0f; else if (ax > 1.0f) ax = 1.0f;

            int p00 = (iy * dw + ix) * 3;
            int p01 = p00 + 3;
            int p10 = p00 + dw * 3;
            int p11 = p10 + 3;
            float w00 = (1.0f - ax) * (1.0f - wy);
            float w01 = ax * (1.0f - wy);
            float w10 = (1.0f - ax) * wy;
            float w11 = ax * wy;
            float r = rgb[p00] * w00 + rgb[p01] * w01 + rgb[p10] * w10 + rgb[p11] * w11;
            float g = rgb[p00 + 1] * w00 + rgb[p01 + 1] * w01 + rgb[p10 + 1] * w10 + rgb[p11 + 1] * w11;
            float b = rgb[p00 + 2] * w00 + rgb[p01 + 2] * w01 + rgb[p10 + 2] * w10 + rgb[p11 + 2] * w11;
            if (r < 0.0f) r = 0.0f;
            if (g < 0.0f) g = 0.0f;
            if (b < 0.0f) b = 0.0f;

            int rx = (int)lroundf(anchor_x);
            if (rx < 0) rx = 0; else if (rx >= raw_w) rx = raw_w - 1;

            size_t idx = (size_t)oy * out_w + ox;
            float L = 0.2126f * r + 0.7152f * g + 0.0722f * b;
            float Lref = vcam_f16_to_f32(ref_row[rx]);

            float tol = deghost_k * (0.05f + 0.35f * Lref) + noise_tol;
            float dd = (L - Lref) / tol;
            float d2 = dd * dd;
            float wm = 1.0f / (1.0f + d2 * d2);

            float w = wm;
            if (bracket) {
                /* Mertens-style exposure fusion weights:
                 * well-exposedness (Gaussian around 0.5), saturation, clipping penalty. */
                float we_r = expf(-0.5f * ((r - 0.5f) / 0.2f) * ((r - 0.5f) / 0.2f));
                float we_g = expf(-0.5f * ((g - 0.5f) / 0.2f) * ((g - 0.5f) / 0.2f));
                float we_b = expf(-0.5f * ((b - 0.5f) / 0.2f) * ((b - 0.5f) / 0.2f));
                float we = we_r * we_g * we_b;
                if (we < 1e-6f) we = 1e-6f;
                float mean = (r + g + b) / 3.0f;
                float sat = sqrtf(((r - mean) * (r - mean) + (g - mean) * (g - mean) + (b - mean) * (b - mean)) / 3.0f);
                float mx = r > g ? r : g;
                if (b > mx) mx = b;
                if (mx > clip_level) we *= 0.02f;
                w *= we * (1.0f + sat);
            }

            uint32_t wq = (uint32_t)(w * 256.0f + 0.5f);
            if (wq > 0) {
                uint32_t nw = (uint32_t)acc_w_u16[idx] + wq;
                acc_w_u16[idx] = (uint16_t)(nw > 65000u ? 65000u : nw);
                uint16_t *ar = acc_rgb_f16 + idx * 3;
                ar[0] = vcam_f32_to_f16(vcam_f16_to_f32(ar[0]) + w * r);
                ar[1] = vcam_f32_to_f16(vcam_f16_to_f32(ar[1]) + w * g);
                ar[2] = vcam_f32_to_f16(vcam_f16_to_f32(ar[2]) + w * b);
                acc_l2_f16[idx] = vcam_f32_to_f16(vcam_f16_to_f32(acc_l2_f16[idx]) + w * L * L);
            }
        }
    }
    free(rgb);
}

/* ------------------------------------------------------------------ */
/* Finish stage colour conversions                                     */
/* ------------------------------------------------------------------ */
void vcam_ccm_rgb_to_ycc(const float *r_in, const float *g_in, const float *b_in,
                         float *y_out, float *c1_out, float *c2_out,
                         size_t n, const float ccm[9]) {
    const float m0 = ccm[0], m1 = ccm[1], m2 = ccm[2];
    const float m3 = ccm[3], m4 = ccm[4], m5 = ccm[5];
    const float m6 = ccm[6], m7 = ccm[7], m8 = ccm[8];
    for (size_t i = 0; i < n; i++) {
        float r = r_in[i], g = g_in[i], b = b_in[i];
        float R = m0 * r + m1 * g + m2 * b; if (R < 0.0f) R = 0.0f;
        float G = m3 * r + m4 * g + m5 * b; if (G < 0.0f) G = 0.0f;
        float B = m6 * r + m7 * g + m8 * b; if (B < 0.0f) B = 0.0f;
        float Y = 0.2126f * R + 0.7152f * G + 0.0722f * B;
        y_out[i] = Y;
        c1_out[i] = R - Y;
        c2_out[i] = B - Y;
    }
}

void vcam_ycc_to_rgb(const float *y_in, const float *c1_in, const float *c2_in,
                     float *r_out, float *g_out, float *b_out, size_t n) {
    for (size_t i = 0; i < n; i++) {
        float Y = y_in[i];
        float R = Y + c1_in[i];
        float B = Y + c2_in[i];
        float G = (Y - 0.2126f * R - 0.0722f * B) / 0.7152f;
        r_out[i] = R;
        g_out[i] = G;
        b_out[i] = B;
    }
}

void vcam_rgb_to_luma(const float *r, const float *g, const float *b, float *y, size_t n) {
    size_t i = 0;
#if VCAM_NEON
    const float32x4_t cr = vdupq_n_f32(0.2126f);
    const float32x4_t cg = vdupq_n_f32(0.7152f);
    const float32x4_t cb = vdupq_n_f32(0.0722f);
    for (; i + 4 <= n; i += 4) {
        float32x4_t acc = vmulq_f32(cr, vld1q_f32(r + i));
        acc = vfmaq_f32(acc, cg, vld1q_f32(g + i));
        acc = vfmaq_f32(acc, cb, vld1q_f32(b + i));
        vst1q_f32(y + i, acc);
    }
#endif
    for (; i < n; i++) y[i] = 0.2126f * r[i] + 0.7152f * g[i] + 0.0722f * b[i];
}

/* ------------------------------------------------------------------ */
/* Bilateral / blur                                                    */
/* ------------------------------------------------------------------ */
void vcam_bilateral_h(const float *src, const float *guide, const float *sigma_map,
                      float *dst, int w, int h, int radius, float range_k) {
    for (int y = 0; y < h; y++) {
        size_t off = (size_t)y * w;
        const float *s = src + off, *g = guide + off, *sm = sigma_map ? sigma_map + off : NULL;
        float *d = dst + off;
        for (int x = 0; x < w; x++) {
            float gc = g[x];
            float rng = range_k * (sm ? sm[x] : 1.0f);
            if (rng < 1e-5f) rng = 1e-5f;
            float inv = 1.0f / rng;
            float acc = s[x], wsum = 1.0f;
            int k0 = x - radius; if (k0 < 0) k0 = 0;
            int k1 = x + radius; if (k1 > w - 1) k1 = w - 1;
            for (int k = k0; k <= k1; k++) {
                if (k == x) continue;
                float t = (g[k] - gc) * inv;
                float wg = 1.0f / (1.0f + t * t);
                wg *= wg;
                int dist = k > x ? k - x : x - k;
                wg *= (float)(radius + 1 - dist) / (float)(radius + 1);
                acc += s[k] * wg;
                wsum += wg;
            }
            d[x] = acc / wsum;
        }
    }
}

void vcam_bilateral_v(const float *src, const float *guide, const float *sigma_map,
                      float *dst, int w, int h, int radius, float range_k) {
    for (int y = 0; y < h; y++) {
        for (int x = 0; x < w; x++) {
            size_t idx = (size_t)y * w + x;
            float gc = guide[idx];
            float rng = range_k * (sigma_map ? sigma_map[idx] : 1.0f);
            if (rng < 1e-5f) rng = 1e-5f;
            float inv = 1.0f / rng;
            float acc = src[idx], wsum = 1.0f;
            int k0 = y - radius; if (k0 < 0) k0 = 0;
            int k1 = y + radius; if (k1 > h - 1) k1 = h - 1;
            for (int k = k0; k <= k1; k++) {
                if (k == y) continue;
                size_t j = (size_t)k * w + x;
                float t = (guide[j] - gc) * inv;
                float wg = 1.0f / (1.0f + t * t);
                wg *= wg;
                int dist = k > y ? k - y : y - k;
                wg *= (float)(radius + 1 - dist) / (float)(radius + 1);
                acc += src[j] * wg;
                wsum += wg;
            }
            dst[idx] = acc / wsum;
        }
    }
}

static inline int clampi(int v, int lo, int hi) { return v < lo ? lo : (v > hi ? hi : v); }

void vcam_blur_h(const float *src, float *dst, int w, int h, const float *kernel, int radius) {
    for (int y = 0; y < h; y++) {
        const float *s = src + (size_t)y * w;
        float *d = dst + (size_t)y * w;
        int x = 0;
        int inner_start = radius;
#if VCAM_NEON
        int inner_end = w - radius;
#else
        int inner_end = w - radius;
        (void)inner_end;
#endif
        for (; x < w && x < inner_start; x++) {
            float acc = 0.0f;
            for (int k = -radius; k <= radius; k++) acc += s[clampi(x + k, 0, w - 1)] * kernel[k + radius];
            d[x] = acc;
        }
#if VCAM_NEON
        for (; x + 4 <= inner_end; x += 4) {
            float32x4_t acc = vdupq_n_f32(0.0f);
            for (int k = -radius; k <= radius; k++) {
                acc = vfmaq_n_f32(acc, vld1q_f32(s + x + k), kernel[k + radius]);
            }
            vst1q_f32(d + x, acc);
        }
#endif
        for (; x < w; x++) {
            float acc = 0.0f;
            for (int k = -radius; k <= radius; k++) acc += s[clampi(x + k, 0, w - 1)] * kernel[k + radius];
            d[x] = acc;
        }
    }
}

void vcam_blur_v(const float *src, float *dst, int w, int h, const float *kernel, int radius) {
    for (int y = 0; y < h; y++) {
        float *d = dst + (size_t)y * w;
        memset(d, 0, sizeof(float) * (size_t)w);
        for (int k = -radius; k <= radius; k++) {
            int yy = clampi(y + k, 0, h - 1);
            const float *s = src + (size_t)yy * w;
            float kv = kernel[k + radius];
            for (int x = 0; x < w; x++) d[x] += s[x] * kv;
        }
    }
}

/* ------------------------------------------------------------------ */
/* Fast running-sum box blur (O(1) per pixel)                          */
/* ------------------------------------------------------------------ */
void vcam_box_blur_h(const float *src, float *dst, int w, int h, int radius) {
    if (radius < 1 || w <= 0 || h <= 0) {
        if (src != dst) memcpy(dst, src, sizeof(float) * (size_t)w * (size_t)h);
        return;
    }
    float inv = 1.0f / (float)(2 * radius + 1);
    for (int y = 0; y < h; y++) {
        const float *s = src + (size_t)y * w;
        float *d = dst + (size_t)y * w;
        float sum = 0.0f;
        for (int k = -radius; k <= radius; k++) {
            int idx = k < 0 ? 0 : (k >= w ? w - 1 : k);
            sum += s[idx];
        }
        for (int x = 0; x < w; x++) {
            d[x] = sum * inv;
            int out_idx = x - radius;
            int in_idx = x + radius + 1;
            if (out_idx < 0) out_idx = 0;
            if (in_idx >= w) in_idx = w - 1;
            sum += s[in_idx] - s[out_idx];
        }
    }
}

void vcam_box_blur_v(const float *src, float *dst, int w, int h, int radius) {
    if (radius < 1 || w <= 0 || h <= 0) {
        if (src != dst) memcpy(dst, src, sizeof(float) * (size_t)w * (size_t)h);
        return;
    }
    float inv = 1.0f / (float)(2 * radius + 1);
    float *colsum = (float *)malloc(sizeof(float) * (size_t)w);
    if (!colsum) return;
    for (int x = 0; x < w; x++) {
        float sum = 0.0f;
        for (int k = -radius; k <= radius; k++) {
            int yy = k < 0 ? 0 : (k >= h ? h - 1 : k);
            sum += src[(size_t)yy * w + x];
        }
        colsum[x] = sum;
    }
    for (int y = 0; y < h; y++) {
        float *d = dst + (size_t)y * w;
        for (int x = 0; x < w; x++) d[x] = colsum[x] * inv;
        int out_y = y - radius; if (out_y < 0) out_y = 0;
        int in_y = y + radius + 1; if (in_y >= h) in_y = h - 1;
        const float *ro = src + (size_t)out_y * w;
        const float *ri = src + (size_t)in_y * w;
        for (int x = 0; x < w; x++) colsum[x] += ri[x] - ro[x];
    }
    free(colsum);
}

/* Edge-preserving guided filter. */
void vcam_guided_filter(const float *src, const float *guide, const float *sigma_map,
                        float *dst, int w, int h, int radius, float range_k) {
    if (w <= 0 || h <= 0) return;
    if (radius < 1) radius = 1;
    size_t n = (size_t)w * (size_t)h;
    /* copy guide so src/dst aliasing is safe */
    float *I = (float *)malloc(n * sizeof(float));
    float *p = (float *)malloc(n * sizeof(float));
    float *mean_I = (float *)malloc(n * sizeof(float));
    float *mean_p = (float *)malloc(n * sizeof(float));
    float *mean_Ip = (float *)malloc(n * sizeof(float));
    float *mean_II = (float *)malloc(n * sizeof(float));
    float *a = (float *)malloc(n * sizeof(float));
    float *b = (float *)malloc(n * sizeof(float));
    float *tmp = (float *)malloc(n * sizeof(float));
    if (!I || !p || !mean_I || !mean_p || !mean_Ip || !mean_II || !a || !b || !tmp) {
        free(I); free(p); free(mean_I); free(mean_p); free(mean_Ip); free(mean_II); free(a); free(b); free(tmp);
        if (src != dst) memcpy(dst, src, sizeof(float) * n);
        return;
    }
    for (size_t i = 0; i < n; i++) { I[i] = guide[i]; p[i] = src[i]; }

    /* box blur guide -> mean_I */
    vcam_box_blur_h(I, mean_I, w, h, radius);
    vcam_box_blur_v(mean_I, mean_I, w, h, radius);
    /* box blur src -> mean_p */
    vcam_box_blur_h(p, mean_p, w, h, radius);
    vcam_box_blur_v(mean_p, mean_p, w, h, radius);
    /* guide*src -> tmp -> mean_Ip */
    for (size_t i = 0; i < n; i++) tmp[i] = I[i] * p[i];
    vcam_box_blur_h(tmp, mean_Ip, w, h, radius);
    vcam_box_blur_v(mean_Ip, mean_Ip, w, h, radius);
    /* guide*guide -> tmp -> mean_II */
    for (size_t i = 0; i < n; i++) tmp[i] = I[i] * I[i];
    vcam_box_blur_h(tmp, mean_II, w, h, radius);
    vcam_box_blur_v(mean_II, mean_II, w, h, radius);

    for (size_t i = 0; i < n; i++) {
        float varI = mean_II[i] - mean_I[i] * mean_I[i];
        if (varI < 0.0f) varI = 0.0f;
        float sig = sigma_map ? sigma_map[i] : 1.0f;
        if (sig < 1e-4f) sig = 1e-4f;
        float eps = range_k * range_k * sig * sig;
        float cov = mean_Ip[i] - mean_I[i] * mean_p[i];
        a[i] = cov / (varI + eps);
        b[i] = mean_p[i] - a[i] * mean_I[i];
    }
    /* blur a,b */
    /* a -> tmp (mean_a) */
    vcam_box_blur_h(a, tmp, w, h, radius);
    vcam_box_blur_v(tmp, tmp, w, h, radius);
    /* b -> mean_p (reuse) */
    vcam_box_blur_h(b, mean_p, w, h, radius);
    vcam_box_blur_v(mean_p, mean_p, w, h, radius);

    for (size_t i = 0; i < n; i++) {
        dst[i] = tmp[i] * I[i] + mean_p[i];
    }

    free(I); free(p); free(mean_I); free(mean_p); free(mean_Ip); free(mean_II); free(a); free(b); free(tmp);
}

/* Accumulate a tile using a pre-demosaiced full-frame RGB buffer (no per-tile malloc). */
void vcam_accumulate_tile_rgb(
    const float *frame_rgb, int raw_w, int raw_h,
    float shift_x, float shift_y,
    const uint16_t *ref_g_f16,
    int out_w, int out_h, float origin_x, float origin_y, float inv_scale,
    int tile_x, int tile_y, int tile_w, int tile_h,
    uint16_t *acc_rgb_f16, uint16_t *acc_w_u16, uint16_t *acc_l2_f16,
    float deghost_k, float noise_tol,
    int bracket, float clip_level) {
    if (tile_w <= 0 || tile_h <= 0) return;
    if (inv_scale <= 1e-6f) inv_scale = 1.0f;
    if (raw_w < 2 || raw_h < 2 || !frame_rgb) return;

    for (int j = 0; j < tile_h; j++) {
        int oy = tile_y + j;
        if (oy >= out_h) break;
        float anchor_y = origin_y + ((float)oy + 0.5f) * inv_scale - 0.5f;
        float fy = anchor_y + shift_y;
        int iy = (int)floorf(fy);
        float wy = fy - (float)iy;
        if (iy < 0) { iy = 0; wy = 0.0f; }
        if (iy > raw_h - 2) { iy = raw_h - 2; wy = 1.0f; }
        int ry = (int)lroundf(anchor_y);
        if (ry < 0) ry = 0; else if (ry >= raw_h) ry = raw_h - 1;
        const uint16_t *ref_row = ref_g_f16 + (size_t)ry * raw_w;

        for (int i = 0; i < tile_w; i++) {
            int ox = tile_x + i;
            if (ox >= out_w) break;
            float anchor_x = origin_x + ((float)ox + 0.5f) * inv_scale - 0.5f;
            float fx = anchor_x + shift_x;
            int ix = (int)floorf(fx);
            float ax = fx - (float)ix;
            if (ix < 0) { ix = 0; ax = 0.0f; }
            if (ix > raw_w - 2) { ix = raw_w - 2; ax = 1.0f; }
            if (ax < 0.0f) ax = 0.0f; else if (ax > 1.0f) ax = 1.0f;

            int p00 = (iy * raw_w + ix) * 3;
            int p01 = p00 + 3;
            int p10 = p00 + raw_w * 3;
            int p11 = p10 + 3;
            float w00 = (1.0f - ax) * (1.0f - wy);
            float w01 = ax * (1.0f - wy);
            float w10 = (1.0f - ax) * wy;
            float w11 = ax * wy;
            float r = frame_rgb[p00] * w00 + frame_rgb[p01] * w01 + frame_rgb[p10] * w10 + frame_rgb[p11] * w11;
            float g = frame_rgb[p00 + 1] * w00 + frame_rgb[p01 + 1] * w01 + frame_rgb[p10 + 1] * w10 + frame_rgb[p11 + 1] * w11;
            float b = frame_rgb[p00 + 2] * w00 + frame_rgb[p01 + 2] * w01 + frame_rgb[p10 + 2] * w10 + frame_rgb[p11 + 2] * w11;
            if (r < 0.0f) r = 0.0f;
            if (g < 0.0f) g = 0.0f;
            if (b < 0.0f) b = 0.0f;

            int rx = (int)lroundf(anchor_x);
            if (rx < 0) rx = 0; else if (rx >= raw_w) rx = raw_w - 1;

            size_t idx = (size_t)oy * out_w + ox;
            float L = 0.2126f * r + 0.7152f * g + 0.0722f * b;
            float Lref = vcam_f16_to_f32(ref_row[rx]);

            float tol = deghost_k * (0.05f + 0.35f * Lref) + noise_tol;
            float dd = (L - Lref) / tol;
            float d2 = dd * dd;
            float wm = 1.0f / (1.0f + d2 * d2);

            float w = wm;
            if (bracket) {
                float we_r = expf(-0.5f * ((r - 0.5f) / 0.2f) * ((r - 0.5f) / 0.2f));
                float we_g = expf(-0.5f * ((g - 0.5f) / 0.2f) * ((g - 0.5f) / 0.2f));
                float we_b = expf(-0.5f * ((b - 0.5f) / 0.2f) * ((b - 0.5f) / 0.2f));
                float we = we_r * we_g * we_b;
                if (we < 1e-6f) we = 1e-6f;
                float mean = (r + g + b) / 3.0f;
                float sat = sqrtf(((r - mean) * (r - mean) + (g - mean) * (g - mean) + (b - mean) * (b - mean)) / 3.0f);
                float mx = r > g ? r : g;
                if (b > mx) mx = b;
                if (mx > clip_level) we *= 0.02f;
                w *= we * (1.0f + sat);
            }

            uint32_t wq = (uint32_t)(w * 256.0f + 0.5f);
            if (wq > 0) {
                uint32_t nw = (uint32_t)acc_w_u16[idx] + wq;
                acc_w_u16[idx] = (uint16_t)(nw > 65000u ? 65000u : nw);
                uint16_t *ar = acc_rgb_f16 + idx * 3;
                ar[0] = vcam_f32_to_f16(vcam_f16_to_f32(ar[0]) + w * r);
                ar[1] = vcam_f32_to_f16(vcam_f16_to_f32(ar[1]) + w * g);
                ar[2] = vcam_f32_to_f16(vcam_f16_to_f32(ar[2]) + w * b);
                acc_l2_f16[idx] = vcam_f32_to_f16(vcam_f16_to_f32(acc_l2_f16[idx]) + w * L * L);
            }
        }
    }
}
