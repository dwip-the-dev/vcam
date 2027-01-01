//! Image encode / decode helpers (JPEG 4:4:4, PNG16, PNG8, JPEG decode).

use crate::color::PlanarRgb;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

/// Encode RGB8 interleaved pixels as JPEG. `chroma_444` selects 4:4:4 sampling.
pub fn encode_jpeg_rgb8(rgb: &[u8], w: usize, h: usize, quality: u8, chroma_444: bool) -> Result<Vec<u8>, String> {
    if rgb.len() < w * h * 3 {
        return Err("encode_jpeg_rgb8: buffer too small".into());
    }
    if w == 0 || h == 0 || w > 65535 || h > 65535 {
        return Err(format!("invalid JPEG dimensions {w}x{h}"));
    }
    let mut out = Vec::new();
    {
        let mut enc = Encoder::new(&mut out, quality.clamp(1, 100));
        if chroma_444 {
            enc.set_sampling_factor(SamplingFactor::F_1_1);
        }
        enc.encode(rgb, w as u16, h as u16, ColorType::Rgb).map_err(|e| format!("jpeg encode failed: {e}"))?;
    }
    Ok(out)
}

/// Convert display-referred [0,1] planar RGB to interleaved 8-bit with ordered
/// (triangular) dithering to avoid banding in gradients.
pub fn planes_to_rgb8(img: &PlanarRgb) -> Vec<u8> {
    const BAYER: [[f32; 4]; 4] = [
        [0.0, 8.0, 2.0, 10.0],
        [12.0, 4.0, 14.0, 6.0],
        [3.0, 11.0, 1.0, 9.0],
        [15.0, 7.0, 13.0, 5.0],
    ];
    let n = img.n();
    let mut out = vec![0u8; n * 3];
    for y in 0..img.h {
        for x in 0..img.w {
            let i = y * img.w + x;
            // symmetric dither around the quantization point
            let d = (BAYER[y & 3][x & 3] / 16.0 - 0.5) * 0.5;
            let r = (img.r[i] * 255.0 + 0.5 + d).clamp(0.0, 255.0);
            let g = (img.g[i] * 255.0 + 0.5 + d).clamp(0.0, 255.0);
            let b = (img.b[i] * 255.0 + 0.5 + d).clamp(0.0, 255.0);
            out[i * 3] = r as u8;
            out[i * 3 + 1] = g as u8;
            out[i * 3 + 2] = b as u8;
        }
    }
    out
}

pub fn encode_jpeg_planes(img: &PlanarRgb, quality: u8, chroma_444: bool) -> Result<Vec<u8>, String> {
    let rgb8 = planes_to_rgb8(img);
    encode_jpeg_rgb8(&rgb8, img.w, img.h, quality, chroma_444)
}

pub fn encode_png8_planes(img: &PlanarRgb) -> Result<Vec<u8>, String> {
    let rgb8 = planes_to_rgb8(img);
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.w as u32, img.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| format!("png header failed: {e}"))?;
        writer.write_image_data(&rgb8).map_err(|e| format!("png encode failed: {e}"))?;
    }
    Ok(out)
}

/// 16-bit lossless master (big-endian samples per PNG spec).
pub fn encode_png16_planes(img: &PlanarRgb) -> Result<Vec<u8>, String> {
    let n = img.n();
    let mut data = vec![0u8; n * 6];
    for i in 0..n {
        let vals = [img.r[i], img.g[i], img.b[i]];
        for c in 0..3 {
            let v = (vals[c].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
            data[(i * 3 + c) * 2] = (v >> 8) as u8;
            data[(i * 3 + c) * 2 + 1] = (v & 0xFF) as u8;
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, img.w as u32, img.h as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Sixteen);
        let mut writer = enc.write_header().map_err(|e| format!("png header failed: {e}"))?;
        writer.write_image_data(&data).map_err(|e| format!("png encode failed: {e}"))?;
    }
    Ok(out)
}

/// Decode a JPEG or PNG into RGB8 interleaved pixels.
pub fn decode_image_rgb8(bytes: &[u8]) -> Result<(Vec<u8>, usize, usize), String> {
    if bytes.len() < 8 {
        return Err("image too small".into());
    }
    if bytes[0] == 0xFF && bytes[1] == 0xD8 {
        return decode_jpeg_rgb8(bytes);
    }
    if &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return decode_png_rgb8(bytes);
    }
    Err("unsupported image format (expected JPEG or PNG)".into())
}

fn decode_jpeg_rgb8(bytes: &[u8]) -> Result<(Vec<u8>, usize, usize), String> {
    // Fast path: zune-jpeg (SIMD accelerated, outputs RGB for 3-component JPEGs).
    {
        let mut dec = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(bytes));
        if let Ok(pixels) = dec.decode() {
            if let Some(info) = dec.info() {
                let w = info.width as usize;
                let h = info.height as usize;
                let components = info.components as usize;
                if components == 3 && pixels.len() >= w * h * 3 {
                    return Ok((pixels, w, h));
                }
                if components == 1 && pixels.len() >= w * h {
                    let mut v = Vec::with_capacity(w * h * 3);
                    for p in pixels.iter().take(w * h) {
                        v.extend_from_slice(&[*p, *p, *p]);
                    }
                    return Ok((v, w, h));
                }
            }
        }
    }
    // Fallback: jpeg-decoder (handles CMYK and exotic files).
    let mut dec = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
    let pixels = dec.decode().map_err(|e| format!("jpeg decode failed: {e}"))?;
    let info = dec.info().ok_or_else(|| "jpeg decode: missing image info".to_string())?;
    let w = info.width as usize;
    let h = info.height as usize;
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => pixels,
        jpeg_decoder::PixelFormat::L8 => {
            let mut v = Vec::with_capacity(w * h * 3);
            for p in pixels {
                v.extend_from_slice(&[p, p, p]);
            }
            v
        }
        jpeg_decoder::PixelFormat::L16 => {
            let mut v = Vec::with_capacity(w * h * 3);
            for ch in pixels.as_chunks::<2>().0 {
                let p = ((ch[0] as u16 + ch[1] as u16) / 2) as u8;
                v.extend_from_slice(&[p, p, p]);
            }
            v
        }
        jpeg_decoder::PixelFormat::CMYK32 => {
            let mut v = Vec::with_capacity(w * h * 3);
            for ch in pixels.as_chunks::<4>().0 {
                // naive CMYK -> RGB (Adobe inverted CMYK handled by decoder)
                let c = ch[0] as f32 / 255.0;
                let m = ch[1] as f32 / 255.0;
                let y = ch[2] as f32 / 255.0;
                let k = ch[3] as f32 / 255.0;
                v.push(((1.0 - c) * (1.0 - k) * 255.0) as u8);
                v.push(((1.0 - m) * (1.0 - k) * 255.0) as u8);
                v.push(((1.0 - y) * (1.0 - k) * 255.0) as u8);
            }
            v
        }
    };
    if rgb.len() < w * h * 3 {
        return Err("jpeg decode produced short buffer".into());
    }
    Ok((rgb, w, h))
}

fn decode_png_rgb8(bytes: &[u8]) -> Result<(Vec<u8>, usize, usize), String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(|e| format!("png decode failed: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("png decode failed: {e}"))?;
    let w = info.width as usize;
    let h = info.height as usize;
    let src = &buf[..info.buffer_size()];
    let rgb = match info.color_type {
        png::ColorType::Rgb => src.to_vec(),
        png::ColorType::Rgba => {
            let mut v = Vec::with_capacity(w * h * 3);
            for px in src.as_chunks::<4>().0 {
                v.extend_from_slice(&px[..3]);
            }
            v
        }
        png::ColorType::Grayscale => {
            let mut v = Vec::with_capacity(w * h * 3);
            for &p in src {
                v.extend_from_slice(&[p, p, p]);
            }
            v
        }
        png::ColorType::GrayscaleAlpha => {
            let mut v = Vec::with_capacity(w * h * 3);
            for px in src.as_chunks::<2>().0 {
                v.extend_from_slice(&[px[0], px[0], px[0]]);
            }
            v
        }
        png::ColorType::Indexed => return Err("indexed PNG not supported after normalization".into()),
    };
    Ok((rgb, w, h))
}

/// High-quality area-average downscale to fit within `max_dim` (keeps aspect).
pub fn downscale_to_fit(rgb: &[u8], w: usize, h: usize, max_dim: usize) -> (Vec<u8>, usize, usize) {
    if w <= max_dim && h <= max_dim {
        return (rgb.to_vec(), w, h);
    }
    let scale = max_dim as f32 / w.max(h) as f32;
    let dw = ((w as f32 * scale).round() as usize).max(1);
    let dh = ((h as f32 * scale).round() as usize).max(1);
    let mut out = vec![0u8; dw * dh * 3];
    let sx = w as f32 / dw as f32;
    let sy = h as f32 / dh as f32;
    for y in 0..dh {
        let y0 = (y as f32 * sy).floor() as usize;
        let y1 = (((y + 1) as f32 * sy).ceil() as usize).min(h).max(y0 + 1);
        for x in 0..dw {
            let x0 = (x as f32 * sx).floor() as usize;
            let x1 = (((x + 1) as f32 * sx).ceil() as usize).min(w).max(x0 + 1);
            let mut acc = [0u32; 3];
            let mut cnt = 0u32;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = (yy * w + xx) * 3;
                    acc[0] += rgb[p] as u32;
                    acc[1] += rgb[p + 1] as u32;
                    acc[2] += rgb[p + 2] as u32;
                    cnt += 1;
                }
            }
            let o = (y * dw + x) * 3;
            out[o] = (acc[0] / cnt) as u8;
            out[o + 1] = (acc[1] / cnt) as u8;
            out[o + 2] = (acc[2] / cnt) as u8;
        }
    }
    (out, dw, dh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_roundtrip_444() {
        let mut img = PlanarRgb::new(32, 24);
        for y in 0..24 {
            for x in 0..32 {
                let i = y * 32 + x;
                img.r[i] = x as f32 / 31.0;
                img.g[i] = y as f32 / 23.0;
                img.b[i] = 0.5;
            }
        }
        let jpg = encode_jpeg_planes(&img, 97, true).unwrap();
        let (rgb, w, h) = decode_image_rgb8(&jpg).unwrap();
        assert_eq!((w, h), (32, 24));
        assert!((rgb[0] as i32 - 0).abs() <= 6);
        assert!((rgb[(10 * 32 + 20) * 3] as i32 - (20.0 * 255.0 / 31.0) as i32).abs() <= 8);
    }

    #[test]
    fn png16_roundtrip_via_decoder_is_close() {
        let mut img = PlanarRgb::new(16, 16);
        for i in 0..256 {
            img.r[i] = i as f32 / 255.0;
            img.g[i] = 0.25;
            img.b[i] = 0.75;
        }
        let png = encode_png16_planes(&img).unwrap();
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        let (rgb, w, h) = decode_image_rgb8(&png).unwrap();
        assert_eq!((w, h), (16, 16));
        assert!((rgb[100 * 3 + 1] as i32 - 64).abs() <= 1);
    }

    #[test]
    fn downscale_fit() {
        let rgb = vec![128u8; 200 * 100 * 3];
        let (out, w, h) = downscale_to_fit(&rgb, 200, 100, 100);
        assert_eq!((w, h), (100, 50));
        assert_eq!(out.len(), 100 * 50 * 3);
    }
}
