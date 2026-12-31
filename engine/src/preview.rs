//! Preview grading session for Preset Studio: decode once, cache the
//! linearised planar image, grade on every slider change with the same colour
//! pipeline as real captures.

use crate::color::{grade_in_place, PlanarRgb};
use crate::imageio::{decode_image_rgb8, downscale_to_fit, encode_jpeg_planes};
use crate::timing::now_ms;
use crate::xml_preset::{parse_preset, Preset};

pub struct PreviewSession {
    lin: PlanarRgb,
    src_w: usize,
    src_h: usize,
}

impl PreviewSession {
    pub fn create(bytes: &[u8], max_dim: usize) -> Result<Self, String> {
        let max_dim = max_dim.clamp(64, 4096);
        let (rgb8, w, h) = decode_image_rgb8(bytes)?;
        let (small, sw, sh) = downscale_to_fit(&rgb8, w, h, max_dim);
        let lin = PlanarRgb::from_rgb8(sw, sh, &small);
        Ok(Self { lin, src_w: w, src_h: h })
    }

    pub fn width(&self) -> usize {
        self.lin.w
    }
    pub fn height(&self) -> usize {
        self.lin.h
    }
    pub fn info(&self) -> String {
        format!("{}x{} preview={}x{}", self.src_w, self.src_h, self.lin.w, self.lin.h)
    }

    pub fn grade(&self, preset_xml: &str, lut_dir: Option<&str>, quality: u32) -> Result<Vec<u8>, String> {
        let mut preset = match parse_preset(preset_xml) {
            Ok((p, _)) => p,
            Err(_) => Preset::default(),
        };
        preset.clamp();
        let mut img = self.lin.clone();
        grade_in_place(&mut img, &preset, lut_dir, None);
        encode_jpeg_planes(&img, quality.clamp(60, 100) as u8, true)
    }

    /// Grade and return RGB8 (for tests / diagnostics).
    pub fn grade_rgb8(&self, preset: &Preset, lut_dir: Option<&str>) -> (Vec<u8>, usize, usize) {
        let mut img = self.lin.clone();
        grade_in_place(&mut img, preset, lut_dir, None);
        (crate::imageio::planes_to_rgb8(&img), img.w, img.h)
    }

    /// Grade and return the display-referred planar image (for lossless export).
    pub fn grade_planar(&self, preset: &Preset, lut_dir: Option<&str>) -> PlanarRgb {
        let mut img = self.lin.clone();
        grade_in_place(&mut img, preset, lut_dir, None);
        img
    }
}

/// One-shot preview grading (spec entrypoint `preview_grade_image`).
pub fn preview_grade_image(bytes: &[u8], preset_xml: &str, lut_dir: Option<&str>, max_dim: usize, quality: u32) -> Result<Vec<u8>, String> {
    let t0 = now_ms();
    let session = PreviewSession::create(bytes, max_dim)?;
    let out = session.grade(preset_xml, lut_dir, quality)?;
    crate::timing::vcam_log(&format!("VCAM_TIMING stage=preview total_ms={:.1}", now_ms() - t0));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imageio::{decode_image_rgb8, encode_jpeg_planes};

    #[test]
    fn preview_session_grades_changes_output() {
        // synthetic gradient JPEG as a stand-in for a test photo
        let mut img = PlanarRgb::new(96, 64);
        for y in 0..64 {
            for x in 0..96 {
                let i = y * 96 + x;
                img.r[i] = x as f32 / 95.0 * 0.5;
                img.g[i] = y as f32 / 63.0 * 0.4;
                img.b[i] = 0.35;
            }
        }
        let jpg = encode_jpeg_planes(&img, 95, true).unwrap();
        let session = PreviewSession::create(&jpg, 64).unwrap();
        assert!(session.width() <= 64 && session.height() <= 64);
        let neutral = session.grade(&Preset::default().to_xml(), None, 90).unwrap();

        let mut bright = Preset::default();
        bright.tone.exposure_ev = 1.0;
        let bright_jpg = session.grade(&bright.to_xml(), None, 90).unwrap();
        let (a, _, _) = decode_image_rgb8(&neutral).unwrap();
        let (b, _, _) = decode_image_rgb8(&bright_jpg).unwrap();
        let ma = a.iter().map(|&v| v as u64).sum::<u64>() / a.len() as u64;
        let mb = b.iter().map(|&v| v as u64).sum::<u64>() / b.len() as u64;
        assert!(mb > ma + 15, "expected brighter output: {ma} -> {mb}");
    }
}
