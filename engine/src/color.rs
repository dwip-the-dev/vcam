//! Post-merge colour science pipeline.
//!
//! Runs strictly AFTER linear HDR merge / demosaic / denoise. Input is planar
//! scene-linear RGB (anchor-exposure referred). The same function is used for
//! real captures and for Preset Studio previews (the preview image is simply
//! linearised from sRGB first).

use crate::par::{par_range, SendPtr};
use crate::timing::{now_ms, Timings};
use crate::xml_preset::{Preset, BAND_CENTERS, BAND_COUNT, BAND_INNER, BAND_OUTER};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone)]
pub struct PlanarRgb {
    pub w: usize,
    pub h: usize,
    pub r: Vec<f32>,
    pub g: Vec<f32>,
    pub b: Vec<f32>,
}

impl PlanarRgb {
    pub fn new(w: usize, h: usize) -> Self {
        let n = w * h;
        Self { w, h, r: vec![0.0; n], g: vec![0.0; n], b: vec![0.0; n] }
    }
    pub fn from_interleaved(w: usize, h: usize, rgb: &[f32]) -> Self {
        let n = w * h;
        let mut out = Self { w, h, r: Vec::with_capacity(n), g: Vec::with_capacity(n), b: Vec::with_capacity(n) };
        for i in 0..n {
            out.r.push(rgb[i * 3]);
            out.g.push(rgb[i * 3 + 1]);
            out.b.push(rgb[i * 3 + 2]);
        }
        out
    }
    pub fn n(&self) -> usize {
        self.w * self.h
    }
    pub fn from_rgb8(w: usize, h: usize, rgb8: &[u8]) -> Self {
        let n = w * h;
        let mut out = Self::new(w, h);
        for i in 0..n {
            out.r[i] = srgb_to_linear(rgb8[i * 3] as f32 / 255.0);
            out.g[i] = srgb_to_linear(rgb8[i * 3 + 1] as f32 / 255.0);
            out.b[i] = srgb_to_linear(rgb8[i * 3 + 2] as f32 / 255.0);
        }
        out
    }
}

#[inline]
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0 {
        0.0
    } else if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

// ---------------------------------------------------------------------------
// 3D .cube LUT
// ---------------------------------------------------------------------------
#[derive(Debug, Clone)]
pub struct Lut3D {
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// Index = r + g*N + b*N*N (red varies fastest, per the .cube spec).
    pub data: Vec<[f32; 3]>,
}

impl Lut3D {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut size = 0usize;
        let mut dmin = [0.0f32; 3];
        let mut dmax = [1.0f32; 3];
        let mut data: Vec<[f32; 3]> = Vec::new();
        for (lineno, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let mut it = line.split_whitespace();
            let first = it.next().unwrap_or("");
            let upper = first.to_ascii_uppercase();
            if upper == "TITLE" {
                continue;
            }
            if upper == "LUT_3D_SIZE" {
                size = it.next().and_then(|v| v.parse::<usize>().ok()).ok_or_else(|| format!("bad LUT_3D_SIZE at line {}", lineno + 1))?;
                continue;
            }
            if upper == "LUT_1D_SIZE" {
                return Err("1D .cube LUTs are not supported; use a 3D LUT".into());
            }
            if upper == "DOMAIN_MIN" {
                for slot in dmin.iter_mut() {
                    *slot = it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                }
                continue;
            }
            if upper == "DOMAIN_MAX" {
                for slot in dmax.iter_mut() {
                    *slot = it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
                }
                continue;
            }
            if upper == "LUT_3D_INPUT_RANGE" {
                let lo = it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                let hi = it.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
                dmin = [lo; 3];
                dmax = [hi; 3];
                continue;
            }
            // data row: three floats (allow trailing tokens to be ignored)
            let vals: Vec<f32> = line.split_whitespace().filter_map(|v| v.parse::<f32>().ok()).collect();
            if vals.len() >= 3 {
                data.push([vals[0], vals[1], vals[2]]);
            }
        }
        if !(2..=129).contains(&size) {
            return Err(format!("invalid LUT_3D_SIZE {size} (expected 2..=129)"));
        }
        if data.len() != size * size * size {
            return Err(format!("LUT has {} entries, expected {}", data.len(), size * size * size));
        }
        Ok(Self { size, domain_min: dmin, domain_max: dmax, data })
    }

    #[inline]
    fn at(&self, r: usize, g: usize, b: usize) -> [f32; 3] {
        self.data[r + g * self.size + b * self.size * self.size]
    }

    /// Tetrahedral interpolation.
    pub fn sample(&self, rgb: [f32; 3]) -> [f32; 3] {
        let n = self.size;
        let mut p = [0.0f32; 3];
        for c in 0..3 {
            let span = (self.domain_max[c] - self.domain_min[c]).max(1e-6);
            let v = (rgb[c] - self.domain_min[c]) / span;
            p[c] = v.clamp(0.0, 1.0) * (n - 1) as f32;
        }
        let mut i = [0usize; 3];
        let mut f = [0.0f32; 3];
        for c in 0..3 {
            let fl = p[c].floor() as usize;
            i[c] = fl.min(n - 2);
            f[c] = (p[c] - i[c] as f32).clamp(0.0, 1.0);
        }
        let (r, g, b) = (i[0], i[1], i[2]);
        let (fr, fg, fb) = (f[0], f[1], f[2]);
        let c000 = self.at(r, g, b);
        let c111 = self.at(r + 1, g + 1, b + 1);
        let mut out = [0.0f32; 3];
        for ch in 0..3 {
            let v = if fr >= fg {
                if fg >= fb {
                    let c100 = self.at(r + 1, g, b);
                    let c110 = self.at(r + 1, g + 1, b);
                    c000[ch] + fr * (c100[ch] - c000[ch]) + fg * (c110[ch] - c100[ch]) + fb * (c111[ch] - c110[ch])
                } else if fr >= fb {
                    let c100 = self.at(r + 1, g, b);
                    let c101 = self.at(r + 1, g, b + 1);
                    c000[ch] + fr * (c100[ch] - c000[ch]) + fb * (c101[ch] - c100[ch]) + fg * (c111[ch] - c101[ch])
                } else {
                    let c001 = self.at(r, g, b + 1);
                    let c101 = self.at(r + 1, g, b + 1);
                    c000[ch] + fb * (c001[ch] - c000[ch]) + fr * (c101[ch] - c001[ch]) + fg * (c111[ch] - c101[ch])
                }
            } else if fb >= fg {
                let c001 = self.at(r, g, b + 1);
                let c011 = self.at(r, g + 1, b + 1);
                c000[ch] + fb * (c001[ch] - c000[ch]) + fg * (c011[ch] - c001[ch]) + fr * (c111[ch] - c011[ch])
            } else if fb >= fr {
                let c010 = self.at(r, g + 1, b);
                let c011 = self.at(r, g + 1, b + 1);
                c000[ch] + fg * (c010[ch] - c000[ch]) + fb * (c011[ch] - c010[ch]) + fr * (c111[ch] - c011[ch])
            } else {
                let c010 = self.at(r, g + 1, b);
                let c110 = self.at(r + 1, g + 1, b);
                c000[ch] + fg * (c010[ch] - c000[ch]) + fr * (c110[ch] - c010[ch]) + fb * (c111[ch] - c110[ch])
            };
            out[ch] = v;
        }
        out
    }
}

fn lut_cache() -> &'static Mutex<HashMap<String, Arc<Lut3D>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Lut3D>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolve and (cached) load the LUT referenced by a preset. Missing/invalid
/// files are non-fatal: the pipeline simply skips the LUT and logs a warning.
pub fn resolve_lut(preset: &Preset, lut_dir: Option<&str>) -> Option<Arc<Lut3D>> {
    let file = preset.lut.file.trim();
    if file.is_empty() || file.eq_ignore_ascii_case("none") || preset.lut.strength <= 0.0 {
        return None;
    }
    let path = if std::path::Path::new(file).is_absolute() {
        std::path::PathBuf::from(file)
    } else {
        let dir = lut_dir.unwrap_or(".");
        std::path::Path::new(dir).join(file)
    };
    let key = path.to_string_lossy().to_string();
    if let Ok(map) = lut_cache().lock() {
        if let Some(l) = map.get(&key) {
            return Some(l.clone());
        }
    }
    match std::fs::read_to_string(&path) {
        Ok(text) => match Lut3D::parse(&text) {
            Ok(lut) => {
                let arc = Arc::new(lut);
                if let Ok(mut map) = lut_cache().lock() {
                    map.insert(key, arc.clone());
                }
                Some(arc)
            }
            Err(e) => {
                crate::timing::vcam_log(&format!("LUT {} ignored: {}", path.display(), e));
                None
            }
        },
        Err(e) => {
            crate::timing::vcam_log(&format!("LUT {} not found: {}", path.display(), e));
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Tone curve (monotone cubic Hermite / PCHIP)
// ---------------------------------------------------------------------------
pub fn build_curve_lut(points: &[[f32; 2]]) -> Vec<f32> {
    const N: usize = 1025;
    let mut pts: Vec<[f32; 2]> = points.to_vec();
    pts.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-5);
    if pts.len() < 2 {
        return (0..N).map(|i| i as f32 / (N - 1) as f32).collect();
    }
    let k = pts.len();
    let mut h = vec![0.0f32; k - 1];
    let mut d = vec![0.0f32; k - 1];
    for i in 0..k - 1 {
        h[i] = (pts[i + 1][0] - pts[i][0]).max(1e-6);
        d[i] = (pts[i + 1][1] - pts[i][1]) / h[i];
    }
    let mut m = vec![0.0f32; k];
    m[0] = d[0];
    m[k - 1] = d[k - 2];
    for i in 1..k - 1 {
        if d[i - 1] * d[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            let w1 = 2.0 * h[i] + h[i - 1];
            let w2 = h[i] + 2.0 * h[i - 1];
            m[i] = (w1 + w2) / (w1 / d[i - 1] + w2 / d[i]);
        }
    }
    let mut lut = vec![0.0f32; N];
    let mut seg = 0usize;
    for (idx, item) in lut.iter_mut().enumerate() {
        let x = idx as f32 / (N - 1) as f32;
        while seg + 2 < k && x > pts[seg + 1][0] {
            seg += 1;
        }
        let x0 = pts[seg][0];
        let x1 = pts[seg + 1][0];
        let hh = (x1 - x0).max(1e-6);
        let t = ((x - x0) / hh).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        *item = (h00 * pts[seg][1] + h10 * hh * m[seg] + h01 * pts[seg + 1][1] + h11 * hh * m[seg + 1]).clamp(0.0, 1.0);
    }
    lut
}

#[inline]
fn curve_apply(lut: &[f32], v: f32) -> f32 {
    let x = v.clamp(0.0, 1.0) * (lut.len() - 1) as f32;
    let i = x.floor() as usize;
    let i1 = (i + 1).min(lut.len() - 1);
    let f = x - i as f32;
    lut[i] + (lut[i1] - lut[i]) * f
}

// ---------------------------------------------------------------------------
// HSL helpers
// ---------------------------------------------------------------------------
#[inline]
fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = 0.5 * (mx + mn);
    if (mx - mn).abs() < 1e-7 {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let mut h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h *= 60.0;
    if h < 0.0 {
        h += 360.0;
    }
    (h, s.clamp(0.0, 1.0), l)
}

#[inline]
fn hue_to_rgb(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        p + (q - p) * 6.0 * t
    } else if t < 0.5 {
        q
    } else if t < 2.0 / 3.0 {
        p + (q - p) * (2.0 / 3.0 - t) * 6.0
    } else {
        p
    }
}

#[inline]
fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s <= 0.0 {
        return (l, l, l);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hn = (h.rem_euclid(360.0)) / 360.0;
    (hue_to_rgb(p, q, hn + 1.0 / 3.0), hue_to_rgb(p, q, hn), hue_to_rgb(p, q, hn - 1.0 / 3.0))
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Combined tonal + colour grading for one display-referred pixel.
fn grade_pixel(mut r: f32, mut g: f32, mut b: f32, ctx: &GradeCtx) -> [f32; 3] {
    // --- tonal controls on luma (ratio preserving) ---
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let t = &ctx.preset.tone;
    let mut ny = y;
    if t.shadows != 0.0 {
        let m = (1.0 - smoothstep(0.0, 0.55, y)).powf(1.5);
        ny += t.shadows * 0.38 * m;
    }
    if t.highlights != 0.0 {
        let m = smoothstep(0.45, 1.0, y);
        ny += t.highlights * 0.32 * m;
    }
    if t.blacks != 0.0 {
        let m = 1.0 - smoothstep(0.0, 0.30, y);
        ny += t.blacks * 0.14 * m;
    }
    if t.whites != 0.0 {
        let m = smoothstep(0.62, 1.0, y);
        ny += t.whites * 0.14 * m;
    }
    if t.contrast != 0.0 {
        let c = t.contrast;
        if c > 0.0 {
            let k = 3.2 * c;
            let pivot = 0.46;
            let x = (ny - pivot).clamp(-pivot, 1.0 - pivot);
            let span = if x >= 0.0 { 1.0 - pivot } else { pivot };
            let rng = 2.0 * span;
            ny = pivot + span * ((k * x / span).tanh() / k.tanh());
            let _ = rng;
        } else {
            ny = pivot_mix(ny, c);
        }
    }
    if (ny - y).abs() > 1e-7 {
        if y > 1e-4 {
            let f = ny / y;
            r *= f;
            g *= f;
            b *= f;
        } else {
            r += ny - y;
            g += ny - y;
            b += ny - y;
        }
    }
    r = r.clamp(0.0, 1.0);
    g = g.clamp(0.0, 1.0);
    b = b.clamp(0.0, 1.0);

    // --- point tone curve per channel ---
    if ctx.curve_custom {
        r = curve_apply(&ctx.curve_lut, r);
        g = curve_apply(&ctx.curve_lut, g);
        b = curve_apply(&ctx.curve_lut, b);
    }

    // --- HSL bands + vibrance + saturation ---
    let col = &ctx.preset.color;
    let need_hsl = ctx.has_hsl || col.vibrance != 0.0 || col.saturation != 0.0;
    if need_hsl {
        let do_hsl = ctx.has_hsl || col.vibrance != 0.0;
        if do_hsl {
            let (h, mut s, mut l) = rgb_to_hsl(r, g, b);
            let mut changed = false;
            let mut nh = h;
            if ctx.has_hsl && s > 1e-4 {
                let mut dh = 0.0f32;
                let mut sat_mul = 0.0f32;
                let mut dl = 0.0f32;
                for i in 0..BAND_COUNT {
                    let bnd = &col.hsl[i];
                    if bnd.hue == 0.0 && bnd.sat == 0.0 && bnd.lum == 0.0 {
                        continue;
                    }
                    let mut d = (h - BAND_CENTERS[i]).abs();
                    if d > 180.0 {
                        d = 360.0 - d;
                    }
                    let inner = BAND_INNER[i];
                    let outer = BAND_OUTER[i];
                    if d >= inner + outer {
                        continue;
                    }
                    let w = if d <= inner {
                        1.0
                    } else {
                        let tt = (d - inner) / outer;
                        1.0 - (tt * tt * (3.0 - 2.0 * tt))
                    };
                    dh += w * bnd.hue * 26.0;
                    sat_mul += w * bnd.sat;
                    dl += w * bnd.lum * 0.16;
                }
                nh = (h + dh).rem_euclid(360.0);
                s = (s * (1.0 + sat_mul)).clamp(0.0, 1.0);
                l = (l + dl).clamp(0.0, 1.0);
                changed = true;
            }
            if col.vibrance != 0.0 && s > 1e-4 {
                let ns = if col.vibrance > 0.0 {
                    s + col.vibrance * (1.0 - s) * 0.45 * (1.0 - 0.35 * s)
                } else {
                    s * (1.0 + col.vibrance * 0.8)
                };
                s = ns.clamp(0.0, 1.0);
                changed = true;
            }
            if changed {
                let (rr, gg, bb) = hsl_to_rgb(nh, s, l);
                r = rr;
                g = gg;
                b = bb;
            }
        }
        if col.saturation != 0.0 {
            let yl = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let f = 1.0 + col.saturation;
            r = yl + (r - yl) * f;
            g = yl + (g - yl) * f;
            b = yl + (b - yl) * f;
        }
        r = r.clamp(0.0, 1.0);
        g = g.clamp(0.0, 1.0);
        b = b.clamp(0.0, 1.0);
    }

    // --- 3D LUT ---
    if let Some(lut) = &ctx.lut {
        let l = lut.sample([r, g, b]);
        let st = ctx.preset.lut.strength.clamp(0.0, 1.0);
        r = (r + (l[0] - r) * st).clamp(0.0, 1.0);
        g = (g + (l[1] - g) * st).clamp(0.0, 1.0);
        b = (b + (l[2] - b) * st).clamp(0.0, 1.0);
    }
    [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)]
}

#[inline]
fn pivot_mix(y: f32, c: f32) -> f32 {
    let pivot = 0.46;
    pivot + (y - pivot) * (1.0 + c * 0.75)
}

struct GradeCtx {
    preset: Preset,
    curve_lut: Vec<f32>,
    curve_custom: bool,
    has_hsl: bool,
    lut: Option<Arc<Lut3D>>,
}

fn gaussian_kernel(sigma: f32, radius: usize) -> (Vec<f32>, usize) {
    let r = radius.max(1);
    let mut k = Vec::with_capacity(2 * r + 1);
    let mut sum = 0.0f32;
    for i in 0..(2 * r + 1) {
        let x = i as f32 - r as f32;
        let v = (-0.5 * (x / sigma.max(0.3)).powi(2)).exp();
        k.push(v);
        sum += v;
    }
    for v in k.iter_mut() {
        *v /= sum;
    }
    (k, r)
}

fn is_identity_curve(points: &[[f32; 2]]) -> bool {
    points.len() == 2
        && (points[0][0] - 0.0).abs() < 1e-4
        && (points[0][1] - 0.0).abs() < 1e-4
        && (points[1][0] - 1.0).abs() < 1e-4
        && (points[1][1] - 1.0).abs() < 1e-4
}

/// Full pipeline on scene-linear planar RGB (modified in place).
pub fn grade_in_place(rgb: &mut PlanarRgb, preset: &Preset, lut_dir: Option<&str>, timings: Option<&mut Timings>) {
    let w = rgb.w;
    let h = rgb.h;
    let n = w * h;
    if n == 0 {
        return;
    }
    let t0 = now_ms();
    let lut = resolve_lut(preset, lut_dir);
    let has_hsl = preset.color.hsl.iter().any(|b| b.hue != 0.0 || b.sat != 0.0 || b.lum != 0.0);
    let curve_lut = build_curve_lut(&preset.tone_curve);
    let curve_custom = !is_identity_curve(&preset.tone_curve);
    let ctx = GradeCtx { preset: preset.clone(), curve_lut, curve_custom, has_hsl, lut };

    // ---- 1. exposure / WB / CCM (linear) ----
    let ev = preset.tone.exposure_ev;
    let exp_gain = 2.0f32.powf(ev);
    let temp = preset.white_balance.temperature;
    let tint = preset.white_balance.tint;
    let wr = 1.0 + 0.24 * temp + 0.06 * tint;
    let wg = 1.0 - 0.10 * tint;
    let wb_ = 1.0 - 0.24 * temp + 0.06 * tint;
    let ccm = if preset.capture.jw { preset.color.ccm } else { [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] };
    let m = [
        ccm[0] * wr * exp_gain, ccm[1] * wg * exp_gain, ccm[2] * wb_ * exp_gain,
        ccm[3] * wr * exp_gain, ccm[4] * wg * exp_gain, ccm[5] * wb_ * exp_gain,
        ccm[6] * wr * exp_gain, ccm[7] * wg * exp_gain, ccm[8] * wb_ * exp_gain,
    ];
    {
        let pr = SendPtr(rgb.r.as_mut_ptr());
        let pg = SendPtr(rgb.g.as_mut_ptr());
        let pb = SendPtr(rgb.b.as_mut_ptr());
        par_range(n, 4096, move |s, e| unsafe {
            let r = std::slice::from_raw_parts_mut(pr.p().add(s), e - s);
            let g = std::slice::from_raw_parts_mut(pg.p().add(s), e - s);
            let b = std::slice::from_raw_parts_mut(pb.p().add(s), e - s);
            for i in 0..(e - s) {
                let rr = r[i];
                let gg = g[i];
                let bb = b[i];
                r[i] = (m[0] * rr + m[1] * gg + m[2] * bb).max(0.0);
                g[i] = (m[3] * rr + m[4] * gg + m[5] * bb).max(0.0);
                b[i] = (m[6] * rr + m[7] * gg + m[8] * bb).max(0.0);
            }
        });
    }

    // ---- 2. halation (linear, before tone mapping) ----
    if preset.effects.halation > 0.0 && w > 8 && h > 8 {
        let thr = preset.effects.halation_threshold;
        let mut hi = vec![0.0f32; n];
        for i in 0..n {
            let mx = rgb.r[i].max(rgb.g[i]).max(rgb.b[i]);
            if mx > thr {
                let t = ((mx - thr) / (1.0 - thr).max(0.05)).min(2.0);
                hi[i] = t * t * (0.4 + 0.6 * t.min(1.0));
            }
        }
        let rpx = ((preset.effects.halation_radius * w as f32 / 4096.0).round() as usize).clamp(2, 64);
        let sigma = (rpx as f32) * 0.45;
        let (kernel, rad) = gaussian_kernel(sigma, rpx);
        let mut tmp = vec![0f32; n];
        let mut blurred = vec![0f32; n];
        unsafe {
            crate::ffi::vcam_blur_h(hi.as_ptr(), tmp.as_mut_ptr(), w as i32, h as i32, kernel.as_ptr(), rad as i32);
            crate::ffi::vcam_blur_v(tmp.as_ptr(), blurred.as_mut_ptr(), w as i32, h as i32, kernel.as_ptr(), rad as i32);
        }
        let k = preset.effects.halation * 0.75;
        for i in 0..n {
            let gl = blurred[i] * k;
            if gl > 1e-6 {
                rgb.r[i] += gl;
                rgb.g[i] += gl * 0.55;
                rgb.b[i] += gl * 0.30;
            }
        }
    }
    // ---- 2b. highlight bloom (broader, softer glow on bright sources) ----
    if preset.effects.halation > 0.0 && w > 8 && h > 8 {
        let thr = (preset.effects.halation_threshold - 0.05).clamp(0.5, 0.95);
        let mut hi = vec![0.0f32; n];
        for i in 0..n {
            let mx = rgb.r[i].max(rgb.g[i]).max(rgb.b[i]);
            if mx > thr {
                let t = ((mx - thr) / (1.0 - thr).max(0.05)).min(1.5);
                hi[i] = t * t * 0.6;
            }
        }
        let rpx = ((preset.effects.halation_radius * w as f32 / 4096.0).round() as usize).clamp(4, 96) * 2;
        let sigma = (rpx as f32) * 0.5;
        let (kernel, rad) = gaussian_kernel(sigma, rpx);
        let mut tmp = vec![0f32; n];
        let mut blurred = vec![0f32; n];
        unsafe {
            crate::ffi::vcam_blur_h(hi.as_ptr(), tmp.as_mut_ptr(), w as i32, h as i32, kernel.as_ptr(), rad as i32);
            crate::ffi::vcam_blur_v(tmp.as_ptr(), blurred.as_mut_ptr(), w as i32, h as i32, kernel.as_ptr(), rad as i32);
        }
        let k = preset.effects.halation * 0.35;
        for i in 0..n {
            let gl = blurred[i] * k;
            if gl > 1e-6 {
                rgb.r[i] += gl * 1.05;
                rgb.g[i] += gl * 0.95;
                rgb.b[i] += gl * 0.90;
            }
        }
    }

    // ---- 3. shoulder tone map + sRGB OETF ----
    let knee = preset.tone.shoulder.clamp(0.6, 0.98);
    let span = (1.0 - knee).max(0.01);
    {
        let pr = SendPtr(rgb.r.as_mut_ptr());
        let pg = SendPtr(rgb.g.as_mut_ptr());
        let pb = SendPtr(rgb.b.as_mut_ptr());
        par_range(n, 4096, move |s, e| unsafe {
            let r = std::slice::from_raw_parts_mut(pr.p().add(s), e - s);
            let g = std::slice::from_raw_parts_mut(pg.p().add(s), e - s);
            let b = std::slice::from_raw_parts_mut(pb.p().add(s), e - s);
            for i in 0..(e - s) {
                let (mut rr, mut gg, mut bb) = (r[i], g[i], b[i]);
                let mx = rr.max(gg).max(bb);
                if mx > knee {
                    let mapped = knee + span * (1.0 - (-(mx - knee) / span).exp());
                    let f = mapped / mx;
                    rr *= f;
                    gg *= f;
                    bb *= f;
                }
                r[i] = linear_to_srgb(rr);
                g[i] = linear_to_srgb(gg);
                b[i] = linear_to_srgb(bb);
            }
        });
    }
    let t_tone = now_ms();

    // ---- 4. edge-aware micro-detail sharpening on luma ----
    if preset.detail.sharpen > 0.0 && w > 4 && h > 4 {
        let mut y = vec![0.0f32; n];
        unsafe {
            crate::ffi::vcam_rgb_to_luma(rgb.r.as_ptr(), rgb.g.as_ptr(), rgb.b.as_ptr(), y.as_mut_ptr(), n);
        }
        let rad = (preset.detail.radius.round() as usize).clamp(1, 3);
        let (kernel, krad) = gaussian_kernel(preset.detail.radius * 0.85, rad);
        let mut tmp = vec![0.0f32; n];
        let mut blur = vec![0.0f32; n];
        unsafe {
            crate::ffi::vcam_blur_h(y.as_ptr(), tmp.as_mut_ptr(), w as i32, h as i32, kernel.as_ptr(), krad as i32);
            crate::ffi::vcam_blur_v(tmp.as_ptr(), blur.as_mut_ptr(), w as i32, h as i32, kernel.as_ptr(), krad as i32);
        }
        // sigma-linked coring threshold from residual std
        let mut sq = 0.0f32;
        for i in 0..n {
            let d = y[i] - blur[i];
            sq += d * d;
        }
        let sigma = (sq / n as f32).sqrt().clamp(0.001, 0.05);
        let coring = (2.5 * sigma).clamp(0.002, 0.02);
        // local min/max for overshoot clamp
        let mut lmin = vec![0.0f32; n];
        let mut lmax = vec![0.0f32; n];
        for yy in 0..h {
            for xx in 0..w {
                let mut mn = y[yy * w + xx];
                let mut mx = mn;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let xi = (xx as i32 + dx).clamp(0, w as i32 - 1) as usize;
                        let yi = (yy as i32 + dy).clamp(0, h as i32 - 1) as usize;
                        let v = y[yi * w + xi];
                        if v < mn { mn = v; }
                        if v > mx { mx = v; }
                    }
                }
                lmin[yy * w + xx] = mn;
                lmax[yy * w + xx] = mx;
            }
        }
        let amount = preset.detail.sharpen * 1.35;
        let pr = SendPtr(rgb.r.as_mut_ptr());
        let pg = SendPtr(rgb.g.as_mut_ptr());
        let pb = SendPtr(rgb.b.as_mut_ptr());
        let py = SendPtr(y.as_mut_ptr());
        let pbl = SendPtr(blur.as_mut_ptr());
        let plmin = SendPtr(lmin.as_mut_ptr());
        let plmax = SendPtr(lmax.as_mut_ptr());
        par_range(n, 4096, move |s, e| unsafe {
            let r = std::slice::from_raw_parts_mut(pr.p().add(s), e - s);
            let g = std::slice::from_raw_parts_mut(pg.p().add(s), e - s);
            let b = std::slice::from_raw_parts_mut(pb.p().add(s), e - s);
            let ys = std::slice::from_raw_parts(py.p().add(s), e - s);
            let bl = std::slice::from_raw_parts(pbl.p().add(s), e - s);
            let mn = std::slice::from_raw_parts(plmin.p().add(s), e - s);
            let mx = std::slice::from_raw_parts(plmax.p().add(s), e - s);
            for i in 0..(e - s) {
                let mut d = ys[i] - bl[i];
                let ad = d.abs();
                if ad < coring {
                    continue;
                }
                d = d.signum() * (ad - coring);
                let mut boost = d * amount;
                let lim = 0.085;
                boost = lim * (boost / lim).tanh();
                // overshoot clamp to local min/max +/- 0.02
                let lo = mn[i] - 0.02 - ys[i];
                let hi = mx[i] + 0.02 - ys[i];
                boost = boost.clamp(lo, hi);
                r[i] = (r[i] + boost).clamp(0.0, 1.0);
                g[i] = (g[i] + boost).clamp(0.0, 1.0);
                b[i] = (b[i] + boost).clamp(0.0, 1.0);
            }
        });
    }
    // ---- 4b. clarity: edge-aware local contrast (midtones weighted) ----
    if preset.detail.clarity > 0.0 && w > 16 && h > 16 {
        let mut y = vec![0.0f32; n];
        unsafe {
            crate::ffi::vcam_rgb_to_luma(rgb.r.as_ptr(), rgb.g.as_ptr(), rgb.b.as_ptr(), y.as_mut_ptr(), n);
        }
        let rad = ((w as f32 / 220.0).round() as usize).clamp(6, 48);
        let mut blur = vec![0f32; n];
        unsafe {
            // guided (edge-aware) clarity base instead of plain Gaussian
            crate::ffi::vcam_guided_filter(y.as_ptr(), y.as_ptr(), std::ptr::null(), blur.as_mut_ptr(), w as i32, h as i32, rad as i32, 0.1);
        }
        let amount = preset.detail.clarity * 0.70;
        let pr = SendPtr(rgb.r.as_mut_ptr());
        let pg = SendPtr(rgb.g.as_mut_ptr());
        let pb = SendPtr(rgb.b.as_mut_ptr());
        let py = SendPtr(y.as_mut_ptr());
        let pbl = SendPtr(blur.as_mut_ptr());
        par_range(n, 4096, move |s, e| unsafe {
            let r = std::slice::from_raw_parts_mut(pr.p().add(s), e - s);
            let g = std::slice::from_raw_parts_mut(pg.p().add(s), e - s);
            let b = std::slice::from_raw_parts_mut(pb.p().add(s), e - s);
            let ys = std::slice::from_raw_parts(py.p().add(s), e - s);
            let bl = std::slice::from_raw_parts(pbl.p().add(s), e - s);
            for i in 0..(e - s) {
                let yy = ys[i];
                let mid = (4.0 * yy * (1.0 - yy)).clamp(0.0, 1.0);
                let wgt = 0.35 + 0.65 * mid;
                let mut boost = (yy - bl[i]) * amount * wgt;
                let lim = 0.07;
                boost = lim * (boost / lim).tanh();
                r[i] = (r[i] + boost).clamp(0.0, 1.0);
                g[i] = (g[i] + boost).clamp(0.0, 1.0);
                b[i] = (b[i] + boost).clamp(0.0, 1.0);
            }
        });
    }
    let t_denoise_detail = now_ms();

    // ---- 5. per-pixel tonal + colour grading ----
    {
        let pr = SendPtr(rgb.r.as_mut_ptr());
        let pg = SendPtr(rgb.g.as_mut_ptr());
        let pb = SendPtr(rgb.b.as_mut_ptr());
        let ctx_ref = &ctx;
        par_range(n, 2048, move |s, e| unsafe {
            let r = std::slice::from_raw_parts_mut(pr.p().add(s), e - s);
            let g = std::slice::from_raw_parts_mut(pg.p().add(s), e - s);
            let b = std::slice::from_raw_parts_mut(pb.p().add(s), e - s);
            for i in 0..(e - s) {
                let o = grade_pixel(r[i], g[i], b[i], ctx_ref);
                r[i] = o[0];
                g[i] = o[1];
                b[i] = o[2];
            }
        });
    }
    // ---- 6. radial vignette (display domain, post-grade) ----
    if preset.effects.vignette > 0.0 && w > 4 && h > 4 {
        let amount = preset.effects.vignette;
        let cx = (w as f32 - 1.0) * 0.5;
        let cy = (h as f32 - 1.0) * 0.5;
        let pr = SendPtr(rgb.r.as_mut_ptr());
        let pg = SendPtr(rgb.g.as_mut_ptr());
        let pb = SendPtr(rgb.b.as_mut_ptr());
        par_range(n, 4096, move |s, e| unsafe {
            let r = std::slice::from_raw_parts_mut(pr.p().add(s), e - s);
            let g = std::slice::from_raw_parts_mut(pg.p().add(s), e - s);
            let b = std::slice::from_raw_parts_mut(pb.p().add(s), e - s);
            for i in 0..(e - s) {
                let gi = s + i;
                let x = (gi % w) as f32;
                let y = (gi / w) as f32;
                let dx = if cx > 0.0 { (x - cx) / cx } else { 0.0 };
                let dy = if cy > 0.0 { (y - cy) / cy } else { 0.0 };
                let rr = (dx * dx + dy * dy).sqrt().min(1.4);
                let t = smoothstep(0.35, 1.0, rr);
                let factor = (1.0 - amount * t).clamp(0.0, 1.0);
                r[i] *= factor;
                g[i] *= factor;
                b[i] *= factor;
            }
        });
    }
    let t1 = now_ms();
    if let Some(t) = timings {
        t.color_ms += (t1 - t0).max(0.0);
        let _ = (t_tone, t_denoise_detail);
    }
}

/// Grade an already linearised image (preview path).
pub fn grade_preview_in_place(rgb: &mut PlanarRgb, preset: &Preset, lut_dir: Option<&str>) {
    grade_in_place(rgb, preset, lut_dir, None);
}


// ===========================================================================
// Advanced colour science helpers: split toning, film emulation, ACES tone map
// ===========================================================================

/// Split-toning parameters: tint applied to shadows and highlights independently.
#[derive(Debug, Clone, Copy)]
pub struct SplitTone {
    pub shadow_tint: [f32; 3],
    pub highlight_tint: [f32; 3],
    pub balance: f32,
    pub strength: f32,
}

impl Default for SplitTone {
    fn default() -> Self {
        Self {
            shadow_tint: [0.96, 0.92, 1.05],
            highlight_tint: [1.06, 1.02, 0.94],
            balance: 0.5,
            strength: 1.0,
        }
    }
}

/// Alias for `SplitTone`.
pub type SplitToningParams = SplitTone;
pub type SplitToneParams = SplitTone;
pub type SplitToning = SplitTone;

fn split_tone_impl(rgb: &mut PlanarRgb, shadow_tint: [f32; 3], highlight_tint: [f32; 3], balance: f32, strength: f32) {
    let n = rgb.n();
    let balance = balance.clamp(1e-3, 0.999);
    let strength = strength.clamp(0.0, 1.0);
    for i in 0..n {
        let r = rgb.r[i];
        let g = rgb.g[i];
        let b = rgb.b[i];
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let sw = (1.0 - smoothstep(0.0, balance, y)).clamp(0.0, 1.0);
        let hw = smoothstep(balance, 1.0, y).clamp(0.0, 1.0);
        let nr = (r + sw * strength * (shadow_tint[0] - r) + hw * strength * (highlight_tint[0] - r)).clamp(0.0, 1.0);
        let ng = (g + sw * strength * (shadow_tint[1] - g) + hw * strength * (highlight_tint[1] - g)).clamp(0.0, 1.0);
        let nb = (b + sw * strength * (shadow_tint[2] - b) + hw * strength * (highlight_tint[2] - b)).clamp(0.0, 1.0);
        rgb.r[i] = nr;
        rgb.g[i] = ng;
        rgb.b[i] = nb;
    }
}

pub fn split_tone(rgb: &mut PlanarRgb, shadow_tint: [f32; 3], highlight_tint: [f32; 3], balance: f32, strength: f32) {
    split_tone_impl(rgb, shadow_tint, highlight_tint, balance, strength);
}
pub fn apply_split_tone(rgb: &mut PlanarRgb, shadow_tint: [f32; 3], highlight_tint: [f32; 3], balance: f32, strength: f32) {
    split_tone_impl(rgb, shadow_tint, highlight_tint, balance, strength);
}
pub fn apply_split_toning(rgb: &mut PlanarRgb, shadow_tint: [f32; 3], highlight_tint: [f32; 3], balance: f32, strength: f32) {
    split_tone_impl(rgb, shadow_tint, highlight_tint, balance, strength);
}
pub fn split_toning(rgb: &mut PlanarRgb, shadow_tint: [f32; 3], highlight_tint: [f32; 3], balance: f32, strength: f32) {
    split_tone_impl(rgb, shadow_tint, highlight_tint, balance, strength);
}

pub fn split_tone_with(rgb: &mut PlanarRgb, params: SplitTone) {
    split_tone_impl(rgb, params.shadow_tint, params.highlight_tint, params.balance, params.strength);
}
pub fn apply_split_toning_params(rgb: &mut PlanarRgb, params: SplitTone) {
    split_tone_impl(rgb, params.shadow_tint, params.highlight_tint, params.balance, params.strength);
}

pub fn split_tone_hsl(rgb: &mut PlanarRgb, shadow_hue: f32, shadow_sat: f32, highlight_hue: f32, highlight_sat: f32, balance: f32, strength: f32) {
    let st = hsl_to_rgb(shadow_hue, shadow_sat.clamp(0.0, 1.0), 0.5);
    let ht = hsl_to_rgb(highlight_hue, highlight_sat.clamp(0.0, 1.0), 0.5);
    let st = [st.0, st.1, st.2];
    let ht = [ht.0, ht.1, ht.2];
    split_tone_impl(rgb, st, ht, balance, strength);
}
pub fn apply_split_tone_hsl(rgb: &mut PlanarRgb, shadow_hue: f32, shadow_sat: f32, highlight_hue: f32, highlight_sat: f32, balance: f32, strength: f32) {
    split_tone_hsl(rgb, shadow_hue, shadow_sat, highlight_hue, highlight_sat, balance, strength);
}

/// Split-tone a single pixel (display-referred RGB in 0..1).
pub fn split_tone_pixel(r: f32, g: f32, b: f32, shadow_tint: [f32; 3], highlight_tint: [f32; 3], balance: f32, strength: f32) -> [f32; 3] {
    let mut img = PlanarRgb { w: 1, h: 1, r: vec![r], g: vec![g], b: vec![b] };
    split_tone_impl(&mut img, shadow_tint, highlight_tint, balance, strength);
    [img.r[0], img.g[0], img.b[0]]
}

// Film emulation curves
pub fn film_emulation_points(contrast: f32, toe: f32, shoulder: f32) -> Vec<[f32; 2]> {
    let c = contrast.clamp(-1.0, 1.0);
    let t = toe.clamp(0.0, 1.0);
    let sh = shoulder.clamp(0.0, 1.0);
    vec![
        [0.0, 0.0],
        [0.12, (0.12 * (0.6 + 0.4 * t)).clamp(0.0, 1.0)],
        [0.25, (0.25 + c * 0.02).clamp(0.0, 1.0)],
        [0.5, (0.5 + c * 0.04).clamp(0.0, 1.0)],
        [0.75, (0.75 - (1.0 - sh) * 0.06).clamp(0.0, 1.0)],
        [0.88, (0.88 - (1.0 - sh) * 0.08).clamp(0.0, 1.0)],
        [1.0, 1.0],
    ]
}

pub fn build_film_curve(contrast: f32, toe: f32, shoulder: f32) -> Vec<f32> {
    build_curve_lut(&film_emulation_points(contrast, toe, shoulder))
}
pub fn build_film_curve_lut(contrast: f32, toe: f32, shoulder: f32) -> Vec<f32> {
    build_film_curve(contrast, toe, shoulder)
}
pub fn film_emulation_curve(contrast: f32, toe: f32, shoulder: f32) -> Vec<f32> {
    build_film_curve(contrast, toe, shoulder)
}
pub fn film_emulation_lut(contrast: f32, toe: f32, shoulder: f32) -> Vec<f32> {
    build_film_curve(contrast, toe, shoulder)
}
pub fn film_curve(contrast: f32, toe: f32, shoulder: f32) -> Vec<f32> {
    build_film_curve(contrast, toe, shoulder)
}

pub fn apply_film_emulation(rgb: &mut PlanarRgb, curve: &[f32], strength: f32) {
    let strength = strength.clamp(0.0, 1.0);
    let n = rgb.n();
    for i in 0..n {
        let r = rgb.r[i];
        let g = rgb.g[i];
        let b = rgb.b[i];
        let cr = curve_apply(curve, r);
        let cg = curve_apply(curve, g);
        let cb = curve_apply(curve, b);
        rgb.r[i] = (r + (cr - r) * strength).clamp(0.0, 1.0);
        rgb.g[i] = (g + (cg - g) * strength).clamp(0.0, 1.0);
        rgb.b[i] = (b + (cb - b) * strength).clamp(0.0, 1.0);
    }
}
pub fn film_emulate(rgb: &mut PlanarRgb, strength: f32) {
    let curve = build_film_curve(0.35, 0.8, 0.75);
    apply_film_emulation(rgb, &curve, strength);
}
pub fn film_emulation(rgb: &mut PlanarRgb, strength: f32) {
    film_emulate(rgb, strength);
}
pub fn apply_film_emulation_default(rgb: &mut PlanarRgb, strength: f32) {
    film_emulate(rgb, strength);
}

// ACES tone mapping
#[inline]
pub fn aces_tone_map(x: f32) -> f32 {
    let x = x.max(0.0);
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    ((x * (a * x + b)) / (x * (c * x + d) + e)).clamp(0.0, 1.0)
}
pub fn aces_tonemap(x: f32) -> f32 { aces_tone_map(x) }
pub fn aces_filmic(x: f32) -> f32 { aces_tone_map(x) }
pub fn aces(x: f32) -> f32 { aces_tone_map(x) }
pub fn tone_map_aces(x: f32) -> f32 { aces_tone_map(x) }

pub fn aces_tone_map_rgb(r: f32, g: f32, b: f32) -> [f32; 3] {
    let mx = r.max(g).max(b);
    if mx <= 1e-6 {
        return [r, g, b];
    }
    let mapped = aces_tone_map(mx);
    let f = mapped / mx;
    [(r * f).clamp(0.0, 1.0), (g * f).clamp(0.0, 1.0), (b * f).clamp(0.0, 1.0)]
}
pub fn aces_tonemap_rgb(r: f32, g: f32, b: f32) -> [f32; 3] { aces_tone_map_rgb(r, g, b) }

pub fn apply_aces_tone_map(rgb: &mut PlanarRgb) {
    let n = rgb.n();
    for i in 0..n {
        let o = aces_tone_map_rgb(rgb.r[i], rgb.g[i], rgb.b[i]);
        rgb.r[i] = o[0];
        rgb.g[i] = o[1];
        rgb.b[i] = o[2];
    }
}
pub fn apply_aces(rgb: &mut PlanarRgb) { apply_aces_tone_map(rgb); }
pub fn aces_tone_map_in_place(rgb: &mut PlanarRgb) { apply_aces_tone_map(rgb); }
pub fn aces_tonemap_in_place(rgb: &mut PlanarRgb) { apply_aces_tone_map(rgb); }

/// Apply a named tone-mapping operator to a linear scene-referred image in place,
/// converting the result to display-referred sRGB.
pub fn tone_map(rgb: &mut PlanarRgb, mode: &str) {
    match mode.to_ascii_lowercase().as_str() {
        "aces" => apply_aces_tone_map(rgb),
        "film" => {
            let curve = build_film_curve(0.35, 0.8, 0.75);
            apply_film_emulation(rgb, &curve, 1.0);
        }
        _ => {}
    }
}
pub fn apply_tone_map(rgb: &mut PlanarRgb, mode: &str) { tone_map(rgb, mode); }
pub fn tonemap(rgb: &mut PlanarRgb, mode: &str) { tone_map(rgb, mode); }

// Vignette helpers
pub fn apply_vignette(rgb: &mut PlanarRgb, amount: f32) {
    let w = rgb.w;
    let h = rgb.h;
    let n = rgb.n();
    if n == 0 || w < 4 || h < 4 {
        return;
    }
    let amount = amount.clamp(0.0, 1.0);
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    for i in 0..n {
        let x = (i % w) as f32;
        let y = (i / w) as f32;
        let dx = if cx > 0.0 { (x - cx) / cx } else { 0.0 };
        let dy = if cy > 0.0 { (y - cy) / cy } else { 0.0 };
        let rr = (dx * dx + dy * dy).sqrt().min(1.4);
        let t = smoothstep(0.35, 1.0, rr);
        let factor = (1.0 - amount * t).clamp(0.0, 1.0);
        rgb.r[i] *= factor;
        rgb.g[i] *= factor;
        rgb.b[i] *= factor;
    }
}
pub fn vignette(rgb: &mut PlanarRgb, amount: f32) { apply_vignette(rgb, amount); }
pub fn apply_vignette_amount(rgb: &mut PlanarRgb, amount: f32) { apply_vignette(rgb, amount); }


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lut_identity_and_swap_parse() {
        // 2x2x2 LUT that swaps R and B
        let mut txt = String::from("TITLE \"swap\"\nLUT_3D_SIZE 2\n");
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    txt.push_str(&format!("{} {} {}\n", b as f32, g as f32, r as f32));
                }
            }
        }
        let lut = Lut3D::parse(&txt).unwrap();
        let o = lut.sample([1.0, 0.25, 0.0]);
        assert!((o[0] - 0.0).abs() < 1e-5);
        assert!((o[1] - 0.25).abs() < 1e-5);
        assert!((o[2] - 1.0).abs() < 1e-5);
        let o2 = lut.sample([0.25, 0.5, 0.75]);
        assert!((o2[0] - 0.75).abs() < 1e-5 && (o2[1] - 0.5).abs() < 1e-5 && (o2[2] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn grade_preserves_identity_defaults() {
        let mut p = Preset::default();
        p.detail.sharpen = 0.0;
        p.tone.shoulder = 0.98;
        let mut img = PlanarRgb::new(4, 4);
        for i in 0..16 {
            img.r[i] = 0.18;
            img.g[i] = 0.18;
            img.b[i] = 0.18;
        }
        grade_in_place(&mut img, &p, None, None);
        let expected = linear_to_srgb(0.18);
        assert!((img.r[0] - expected).abs() < 1e-3, "got {} expected {}", img.r[0], expected);
    }

    #[test]
    fn hsl_blue_shift_changes_blue_more_than_red() {
        let mut p = Preset::default();
        p.detail.sharpen = 0.0;
        // negative hue shift on the blue band rotates sky blues toward aqua/teal
        p.color.hsl[5].hue = -1.0;
        p.color.hsl[5].sat = 0.5;
        let mut img = PlanarRgb::new(2, 1);
        // pixel 0: blue, pixel 1: red
        img.r[0] = 0.05; img.g[0] = 0.10; img.b[0] = 0.70;
        img.r[1] = 0.70; img.g[1] = 0.08; img.b[1] = 0.05;
        grade_in_place(&mut img, &p, None, None);
        // blue rotated toward aqua: green rises sharply, red stays low
        assert!(img.g[0] > 0.30 && img.r[0] < 0.25, "blue pixel should shift toward teal: {:?}", (img.r[0], img.g[0], img.b[0]));
        // red pixel stays mostly red
        assert!(img.r[1] > img.g[1]);
    }

    #[test]
    fn curve_monotonic_and_endpoints() {
        let lut = build_curve_lut(&[[0.0, 0.0], [0.25, 0.18], [0.5, 0.55], [1.0, 1.0]]);
        assert!((lut[0] - 0.0).abs() < 1e-6);
        assert!((lut[1024] - 1.0).abs() < 1e-6);
        for i in 1..lut.len() {
            assert!(lut[i] >= lut[i - 1] - 1e-4);
        }
    }

    #[test]
    fn vignette_darkens_corners() {
        let mut p = Preset::default();
        p.detail.sharpen = 0.0;
        p.detail.clarity = 0.0;
        p.tone.shoulder = 0.98;
        p.effects.vignette = 0.6;
        let mut img = PlanarRgb::new(16, 16);
        for i in 0..256 {
            img.r[i] = 0.5;
            img.g[i] = 0.5;
            img.b[i] = 0.5;
        }
        grade_in_place(&mut img, &p, None, None);
        let center = img.r[8 * 16 + 8];
        let corner = img.r[0];
        assert!(corner < center, "corner {} center {}", corner, center);
    }
}
