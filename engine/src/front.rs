//! Front camera YUV_420_888 single-frame path.
//!
//! Strictly single frame, light processing, natural colour. No RAW, no burst
//! accumulation, no HDR buffers. Built to be crash-proof.

use crate::color::{grade_in_place, srgb_to_linear, PlanarRgb};
use crate::ffi::{vcam_bilateral_h, vcam_bilateral_v, vcam_ccm_rgb_to_ycc, vcam_ycc_to_rgb};
use crate::imageio::encode_jpeg_planes;
use crate::timing::now_ms;
use crate::xml_preset::{parse_preset, Preset};

/// Convert packed Y (row stride `y_stride`) + packed half-res U/V planes into
/// linear RGB, run light denoise + colour pipeline, and return JPEG bytes.
#[allow(clippy::too_many_arguments)]
pub fn process_front_yuv(
    y: &[u8],
    u: &[u8],
    v: &[u8],
    width: usize,
    height: usize,
    y_stride: usize,
    preset_xml: &str,
    lut_dir: Option<&str>,
    quality: u32,
    rotate_cw: u32,
) -> Result<Vec<u8>, String> {
    if width < 16 || height < 16 || width > 8192 || height > 8192 {
        return Err(format!("invalid front frame size {width}x{height}"));
    }
    let uw = width.div_ceil(2);
    let uh = height.div_ceil(2);
    if y.len() < y_stride * height && y.len() < width * height {
        return Err("Y plane too small".into());
    }
    if u.len() < uw * uh || v.len() < uw * uh {
        return Err(format!("chroma planes too small (need {} bytes each)", uw * uh));
    }
    let y_stride = if y_stride < width { width } else { y_stride };
    let mut preset = match parse_preset(preset_xml) {
        Ok((p, _)) => p,
        Err(_) => Preset::default(),
    };
    preset.clamp();
    // The front camera path is deliberately conservative: no halation, capped detail.
    preset.effects.halation = 0.0;
    preset.detail.sharpen = (preset.detail.sharpen * 0.75).min(0.5);

    let w = width;
    let h = height;
    let n = w * h;
    let mut rgb = PlanarRgb::new(w, h);
    // --- YUV (BT.601 limited range) -> sRGB -> linear ---
    for j in 0..h {
        let row = &y[j * y_stride..j * y_stride + w];
        let urow = &u[(j / 2) * uw..(j / 2) * uw + uw];
        let vrow = &v[(j / 2) * uw..(j / 2) * uw + uw];
        for i in 0..w {
            let yf = ((row[i] as f32 - 16.0) * (255.0 / 219.0)).clamp(0.0, 255.0) / 255.0;
            let uf = (urow[i / 2] as f32 - 128.0) * (255.0 / 224.0) / 255.0;
            let vf = (vrow[i / 2] as f32 - 128.0) * (255.0 / 224.0) / 255.0;
            let r = (yf + 1.402 * vf).clamp(0.0, 1.0);
            let g = (yf - 0.344136 * uf - 0.714136 * vf).clamp(0.0, 1.0);
            let b = (yf + 1.772 * uf).clamp(0.0, 1.0);
            let idx = j * w + i;
            rgb.r[idx] = srgb_to_linear(r);
            rgb.g[idx] = srgb_to_linear(g);
            rgb.b[idx] = srgb_to_linear(b);
        }
    }

    // --- light split luma / chroma denoise (small fixed radius) ---
    let id = [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    unsafe {
        vcam_ccm_rgb_to_ycc(
            rgb.r.as_ptr(), rgb.g.as_ptr(), rgb.b.as_ptr(),
            rgb.r.as_mut_ptr(), rgb.g.as_mut_ptr(), rgb.b.as_mut_ptr(), n, id.as_ptr(),
        );
    }
    let mut tmp = vec![0.0f32; n];
    let luma_k = 0.035 + 0.085 * preset.denoise.luma.clamp(0.0, 1.0);
    let chroma_k = 0.060 + 0.140 * preset.denoise.chroma.clamp(0.0, 1.0);
    unsafe {
        let (r, g, b) = (rgb.r.as_mut_ptr(), rgb.g.as_mut_ptr(), rgb.b.as_mut_ptr());
        let t = tmp.as_mut_ptr();
        vcam_bilateral_h(r, r, std::ptr::null(), t, w as i32, h as i32, 1, luma_k);
        vcam_bilateral_v(t, r, std::ptr::null(), r, w as i32, h as i32, 1, luma_k);
        vcam_bilateral_h(g, r, std::ptr::null(), t, w as i32, h as i32, 2, chroma_k);
        vcam_bilateral_v(t, r, std::ptr::null(), g, w as i32, h as i32, 2, chroma_k);
        vcam_bilateral_h(b, r, std::ptr::null(), t, w as i32, h as i32, 2, chroma_k);
        vcam_bilateral_v(t, r, std::ptr::null(), b, w as i32, h as i32, 2, chroma_k);
        vcam_ycc_to_rgb(r, g, b, r, g, b, n);
    }
    drop(tmp);

    // --- upright rotation according to sensor orientation ---
    if !rotate_cw.is_multiple_of(4) {
        rgb = crate::merge::rotate_rgb_cw(&rgb, rotate_cw % 4);
    }

    // --- colour pipeline (natural, clean) ---
    let mut timings = crate::timing::Timings::default();
    let t0 = now_ms();
    grade_in_place(&mut rgb, &preset, lut_dir, Some(&mut timings));
    // --- encode ---
    let q = quality.clamp(60, 100) as u8;
    let out = encode_jpeg_planes(&rgb, q, preset.output.chroma_444)?;
    let t1 = now_ms();
    crate::timing::vcam_log(&format!(
        "VCAM_TIMING stage=front color_ms={:.1} encode_ms={:.1} total_ms={:.1}",
        timings.color_ms,
        (t1 - t0 - timings.color_ms).max(0.0),
        t1 - t0
    ));
    Ok(out)
}
