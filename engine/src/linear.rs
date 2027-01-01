//! Linear decoding helpers and a compact uncompressed DNG reader/writer.
//!
//! * Reader: uncompressed CFA (PhotometricInterpretation 32803) and LinearRaw
//!   (34892) DNG files, strip layout, 16-bit. Compressed DNGs are rejected with
//!   a clear error.
//! * Writer: 16-bit LinearRaw DNG master for merged frames.

#[derive(Debug, Clone)]
pub struct DngCfa {
    pub width: usize,
    pub height: usize,
    pub cfa: u8,
    pub raw16: Vec<u16>,
    pub black: f32,
    pub white: f32,
    pub wb: [f32; 3],
    pub ccm: [f32; 9],
}

#[derive(Debug, Clone)]
pub struct DngLinear {
    pub width: usize,
    pub height: usize,
    pub r: Vec<f32>,
    pub g: Vec<f32>,
    pub b: Vec<f32>,
}

#[derive(Debug, Clone)]
pub enum DngImage {
    Cfa(DngCfa),
    Linear(DngLinear),
}

// ---------------------------------------------------------------------------
// TIFF helpers
// ---------------------------------------------------------------------------
struct Tiff<'a> {
    data: &'a [u8],
    le: bool,
}
impl<'a> Tiff<'a> {
    fn u16(&self, off: usize) -> Result<u16, String> {
        let b = self.data.get(off..off + 2).ok_or("DNG truncated")?;
        Ok(if self.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    }
    fn u32(&self, off: usize) -> Result<u32, String> {
        let b = self.data.get(off..off + 4).ok_or("DNG truncated")?;
        Ok(if self.le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
    }
    fn i32(&self, off: usize) -> Result<i32, String> {
        Ok(self.u32(off)? as i32)
    }
    fn type_size(t: u16) -> usize {
        match t {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        }
    }
    /// Byte range of a tag's value payload.
    fn payload(&self, entry_off: usize, t: u16, count: u32) -> Result<(usize, usize), String> {
        let nbytes = Self::type_size(t) * count as usize;
        if nbytes <= 4 {
            Ok((entry_off + 8, nbytes))
        } else {
            let off = self.u32(entry_off + 8)? as usize;
            if off + nbytes > self.data.len() {
                return Err("DNG value out of bounds".into());
            }
            Ok((off, nbytes))
        }
    }
    fn values_u32(&self, entry_off: usize, t: u16, count: u32) -> Result<Vec<u32>, String> {
        let (off, _) = self.payload(entry_off, t, count)?;
        let mut v = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            v.push(match t {
                1 | 6 | 7 => self.data[off + i] as u32,
                3 | 8 => self.u16(off + i * 2)? as u32,
                4 | 9 => self.u32(off + i * 4)?,
                _ => return Err(format!("unsupported TIFF type {t} for integer tag")),
            });
        }
        Ok(v)
    }
    fn values_rational(&self, entry_off: usize, t: u16, count: u32) -> Result<Vec<f64>, String> {
        let (off, _) = self.payload(entry_off, t, count)?;
        let mut v = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let (num, den) = match t {
                5 => (self.u32(off + i * 8)? as i64, self.u32(off + i * 8 + 4)? as i64),
                10 => (self.i32(off + i * 8)? as i64, self.i32(off + i * 8 + 4)? as i64),
                _ => return Err("expected RATIONAL tag".into()),
            };
            v.push(if den == 0 { 0.0 } else { num as f64 / den as f64 });
        }
        Ok(v)
    }
    #[allow(dead_code)]
    fn ascii(&self, entry_off: usize, t: u16, count: u32) -> Result<String, String> {
        let (off, n) = self.payload(entry_off, t, count)?;
        let s = String::from_utf8_lossy(&self.data[off..off + n]).trim_end_matches('\0').to_string();
        Ok(s)
    }
}

/// Parse an uncompressed DNG file.
pub fn decode_dng(bytes: &[u8]) -> Result<DngImage, String> {
    if bytes.len() < 16 {
        return Err("file too small to be a DNG".into());
    }
    let le = match &bytes[0..2] {
        b"II" => true,
        b"MM" => false,
        _ => return Err("not a TIFF/DNG file".into()),
    };
    let t = Tiff { data: bytes, le };
    if t.u16(2)? != 42 {
        return Err("invalid TIFF magic".into());
    }
    let ifd_off = t.u32(4)? as usize;
    if ifd_off + 2 > bytes.len() {
        return Err("DNG IFD out of bounds".into());
    }
    let n_entries = t.u16(ifd_off)? as usize;
    if ifd_off + 2 + n_entries * 12 > bytes.len() {
        return Err("DNG IFD truncated".into());
    }
    let mut tags: std::collections::HashMap<u16, (usize, u16, u32)> = std::collections::HashMap::new();
    for i in 0..n_entries {
        let e = ifd_off + 2 + i * 12;
        let tag = t.u16(e)?;
        let typ = t.u16(e + 2)?;
        let cnt = t.u32(e + 4)?;
        tags.insert(tag, (e, typ, cnt));
    }
    let get_u32_1 = |tag: u16, default: Option<u32>| -> Result<u32, String> {
        if let Some(&(e, typ, cnt)) = tags.get(&tag) {
            if cnt == 0 {
                return default.ok_or_else(|| format!("missing required TIFF tag {tag}"));
            }
            let v = t.values_u32(e, typ, cnt.min(1))?;
            Ok(*v.first().unwrap_or(&default.unwrap_or(0)))
        } else {
            default.ok_or_else(|| format!("missing required TIFF tag {tag}"))
        }
    };
    let width = get_u32_1(256, None)? as usize;
    let height = get_u32_1(257, None)? as usize;
    if width == 0 || height == 0 {
        return Err("invalid DNG dimensions".into());
    }
    let compression = get_u32_1(259, Some(1))?;
    if compression != 1 {
        return Err(format!("compressed DNG (Compression={compression}) is not supported; export an uncompressed DNG"));
    }
    let photo = get_u32_1(262, Some(32803))?;
    let spp = get_u32_1(277, Some(1))? as usize;
    if tags.contains_key(&324) {
        return Err("tiled DNG layout is not supported (strip layout only)".into());
    }
    // strips
    let strip_offsets = match tags.get(&273) {
        Some(&(e, typ, cnt)) => {
            if cnt == 0 { return Err("DNG has no StripOffsets".into()); }
            t.values_u32(e, typ, cnt)?
        }
        None => return Err("DNG has no StripOffsets".into()),
    };
    let strip_counts = match tags.get(&279) {
        Some(&(e, typ, cnt)) => {
            if cnt == 0 { return Err("DNG has no StripByteCounts".into()); }
            t.values_u32(e, typ, cnt)?
        }
        None => return Err("DNG has no StripByteCounts".into()),
    };
    let mut raw_bytes = Vec::new();
    for (i, off) in strip_offsets.iter().enumerate() {
        let cnt = *strip_counts.get(i).unwrap_or(&0) as usize;
        let off = *off as usize;
        if cnt == 0 || off + cnt > bytes.len() {
            return Err("DNG strip out of bounds".into());
        }
        raw_bytes.extend_from_slice(&bytes[off..off + cnt]);
    }
    let bits = {
        let b = get_u32_1(258, Some(16))? as usize;
        if b == 0 || b > 16 { 16 } else { b }
    };
    let default_white = ((1u32 << bits) as f32 - 1.0).max(1.0);
    let read_u16 = |raw: &[u8], i: usize| -> u16 {
        let off = i * 2;
        if off + 2 > raw.len() { return 0; }
        let b = &raw[off..off + 2];
        if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }
    };

    let parse_black = |tags: &std::collections::HashMap<u16, (usize, u16, u32)>, t: &Tiff| -> f32 {
        if let Some(&(e, typ, cnt)) = tags.get(&50714) {
            if cnt > 0 {
                if typ == 5 || typ == 10 {
                    if let Ok(v) = t.values_rational(e, typ, cnt) {
                        if !v.is_empty() {
                            return (v.iter().sum::<f64>() / v.len() as f64) as f32;
                        }
                    }
                } else if let Ok(v) = t.values_u32(e, typ, cnt) {
                    if !v.is_empty() {
                        return (v.iter().sum::<u32>() as f64 / v.len() as f64) as f32;
                    }
                }
            }
        }
        0.0
    };
    let parse_white = |tags: &std::collections::HashMap<u16, (usize, u16, u32)>, t: &Tiff, default: f32| -> f32 {
        for &tag in &[50717u16, 42113u16] {
            if let Some(&(e, typ, cnt)) = tags.get(&tag) {
                if cnt > 0 {
                    let vals: Vec<f64> = if typ == 5 || typ == 10 {
                        t.values_rational(e, typ, cnt).unwrap_or_default()
                    } else {
                        t.values_u32(e, typ, cnt).unwrap_or_default().into_iter().map(|x| x as f64).collect()
                    };
                    if let Some(&first) = vals.first() {
                        if first > 0.0 && first.is_finite() {
                            return first as f32;
                        }
                    }
                }
            }
        }
        default
    };

    match photo {
        32803 => {
            if spp != 1 {
                return Err("CFA DNG must have SamplesPerPixel=1".into());
            }
            if raw_bytes.len() < width * height * 2 {
                return Err(format!("DNG pixel data too short ({} < {})", raw_bytes.len(), width * height * 2));
            }
            let mut cfa = 0u8;
            if let Some(&(e, typ, cnt)) = tags.get(&33422) {
                if cnt >= 4 {
                    if let Ok(pat) = t.values_u32(e, typ, cnt) {
                        let key = pat.iter().take(4).map(|&v| v as u8).collect::<Vec<u8>>();
                        cfa = match key.as_slice() {
                            [0, 1, 1, 2] => 0,
                            [1, 0, 2, 1] => 1,
                            [1, 2, 0, 1] => 2,
                            [2, 1, 1, 0] => 3,
                            _ => 0,
                        };
                    }
                }
            }
            let black = parse_black(&tags, &t);
            let white = parse_white(&tags, &t, default_white).max(black + 1.0);
            let mut wb = [1.0f32; 3];
            if let Some(&(e, typ, cnt)) = tags.get(&50728) {
                if cnt >= 3 {
                    let vals: Vec<f64> = if typ == 5 || typ == 10 {
                        t.values_rational(e, typ, cnt).unwrap_or_default()
                    } else {
                        t.values_u32(e, typ, cnt).unwrap_or_default().into_iter().map(|x| x as f64).collect()
                    };
                    if vals.len() >= 3 && vals[0] > 0.0 && vals[1] > 0.0 && vals[2] > 0.0 {
                        wb = [(vals[1] / vals[0]) as f32, 1.0, (vals[1] / vals[2]) as f32];
                    }
                }
            }
            let mut ccm = [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            if let Some(&(e, typ, cnt)) = tags.get(&50721) {
                if cnt >= 9 {
                    let vals: Vec<f64> = if typ == 5 || typ == 10 {
                        t.values_rational(e, typ, cnt).unwrap_or_default()
                    } else {
                        t.values_u32(e, typ, cnt).unwrap_or_default().into_iter().map(|x| x as f64).collect()
                    };
                    if vals.len() >= 9 {
                        for i in 0..9 {
                            if vals[i].is_finite() {
                                ccm[i] = vals[i] as f32;
                            }
                        }
                    }
                }
            }
            let mut raw16 = Vec::with_capacity(width * height);
            for i in 0..width * height {
                raw16.push(read_u16(&raw_bytes, i));
            }
            Ok(DngImage::Cfa(DngCfa { width, height, cfa, raw16, black, white, wb, ccm }))
        }
        34892 => {
            if spp != 3 {
                return Err("LinearRaw DNG must have SamplesPerPixel=3".into());
            }
            let n = width * height;
            if raw_bytes.len() < n * 6 {
                return Err(format!("DNG pixel data too short ({} < {})", raw_bytes.len(), n * 6));
            }
            let black = parse_black(&tags, &t);
            let white = parse_white(&tags, &t, default_white).max(black + 1.0);
            let inv_range = 1.0 / (white - black).max(1.0);
            let mut r = vec![0.0f32; n];
            let mut g = vec![0.0f32; n];
            let mut b = vec![0.0f32; n];
            for i in 0..n {
                let rv = read_u16(&raw_bytes, i * 3) as f32;
                let gv = read_u16(&raw_bytes, i * 3 + 1) as f32;
                let bv = read_u16(&raw_bytes, i * 3 + 2) as f32;
                r[i] = ((rv - black) * inv_range).clamp(0.0, 4.0);
                g[i] = ((gv - black) * inv_range).clamp(0.0, 4.0);
                b[i] = ((bv - black) * inv_range).clamp(0.0, 4.0);
            }
            Ok(DngImage::Linear(DngLinear { width, height, r, g, b }))
        }
        other => Err(format!("unsupported DNG PhotometricInterpretation {other}")),
    }
}

// ---------------------------------------------------------------------------
// TIFF / DNG writer (LinearRaw 16-bit master)
// ---------------------------------------------------------------------------
fn put_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_srational(v: &mut Vec<u8>, num: i32, den: i32) {
    v.extend_from_slice(&num.to_le_bytes());
    v.extend_from_slice(&den.to_le_bytes());
}
fn put_rational(v: &mut Vec<u8>, num: u32, den: u32) {
    v.extend_from_slice(&num.to_le_bytes());
    v.extend_from_slice(&den.to_le_bytes());
}

struct IfdEntry {
    tag: u16,
    typ: u16,
    count: u32,
    blob: Vec<u8>,
}

/// Write a 16-bit linear RGB DNG master (scene-linear, sRGB primaries).
pub fn write_linear_dng(r: &[f32], g: &[f32], b: &[f32], w: usize, h: usize, model: &str) -> Result<Vec<u8>, String> {
    let n = w * h;
    if r.len() < n || g.len() < n || b.len() < n {
        return Err("write_linear_dng: plane size mismatch".into());
    }
    // Preserve highlight headroom: store scene-linear values up to 4x in the
    // 16-bit container (WhiteLevel is written as 65535/4), so bright values
    // above 1.0 survive instead of being hard-clipped.
    const HEADROOM: f32 = 4.0;
    const SCALE: f32 = 65535.0 / HEADROOM;
    let mut data = Vec::with_capacity(n * 6);
    for i in 0..n {
        for v in [r[i], g[i], b[i]] {
            let q = (v.clamp(0.0, HEADROOM) * SCALE + 0.5) as u16;
            data.extend_from_slice(&q.to_le_bytes());
        }
    }
    let mut entries: Vec<IfdEntry> = Vec::new();
    let ascii = |s: &str| -> Vec<u8> { let mut v = s.as_bytes().to_vec(); v.push(0); v };
    let u16s = |xs: &[u16]| -> Vec<u8> { let mut v = Vec::new(); for x in xs { put_u16(&mut v, *x); } v };
    let u32s = |xs: &[u32]| -> Vec<u8> { let mut v = Vec::new(); for x in xs { put_u32(&mut v, *x); } v };

    entries.push(IfdEntry { tag: 254, typ: 4, count: 1, blob: u32s(&[0]) });
    entries.push(IfdEntry { tag: 256, typ: 4, count: 1, blob: u32s(&[w as u32]) });
    entries.push(IfdEntry { tag: 257, typ: 4, count: 1, blob: u32s(&[h as u32]) });
    entries.push(IfdEntry { tag: 258, typ: 3, count: 3, blob: u16s(&[16, 16, 16]) });
    entries.push(IfdEntry { tag: 259, typ: 3, count: 1, blob: u16s(&[1]) });
    entries.push(IfdEntry { tag: 262, typ: 3, count: 1, blob: u16s(&[34892]) });
    entries.push(IfdEntry { tag: 271, typ: 2, count: 5, blob: ascii("vcam") });
    entries.push(IfdEntry { tag: 272, typ: 2, count: model.len() as u32 + 1, blob: ascii(model) });
    entries.push(IfdEntry { tag: 273, typ: 4, count: 1, blob: u32s(&[0]) }); // patched later
    entries.push(IfdEntry { tag: 274, typ: 3, count: 1, blob: u16s(&[1]) });
    entries.push(IfdEntry { tag: 277, typ: 3, count: 1, blob: u16s(&[3]) });
    entries.push(IfdEntry { tag: 278, typ: 4, count: 1, blob: u32s(&[h as u32]) });
    entries.push(IfdEntry { tag: 279, typ: 4, count: 1, blob: u32s(&[(n * 6) as u32]) });
    entries.push(IfdEntry { tag: 284, typ: 3, count: 1, blob: u16s(&[1]) });
    entries.push(IfdEntry { tag: 305, typ: 2, count: 18, blob: ascii("vcam engine 0.1.0") });
    entries.push(IfdEntry { tag: 306, typ: 2, count: 20, blob: ascii("2026:01:01 00:00:00") });
    entries.push(IfdEntry { tag: 50706, typ: 1, count: 4, blob: vec![1, 4, 0, 0] });
    entries.push(IfdEntry { tag: 50707, typ: 1, count: 4, blob: vec![1, 1, 0, 0] });
    entries.push(IfdEntry { tag: 50708, typ: 2, count: 20, blob: ascii("vcam merged master") });
    // ColorMatrix1: camera (sRGB linear primaries) -> XYZ (D65). SRATIONAL[9].
    let cm: [(i32, i32); 9] = [
        (32404542, 10000000), (-15371385, 10000000), (-4985314, 10000000),
        (-9692660, 10000000), (18760108, 10000000), (415560, 10000000),
        (556434, 10000000), (-2040259, 10000000), (10572252, 10000000),
    ];
    let mut cmb = Vec::new();
    for (num, den) in cm {
        put_srational(&mut cmb, num, den);
    }
    entries.push(IfdEntry { tag: 50721, typ: 10, count: 9, blob: cmb });
    let mut neu = Vec::new();
    put_rational(&mut neu, 1, 1);
    put_rational(&mut neu, 1, 1);
    put_rational(&mut neu, 1, 1);
    entries.push(IfdEntry { tag: 50728, typ: 5, count: 3, blob: neu });
    entries.push(IfdEntry { tag: 50778, typ: 3, count: 1, blob: u16s(&[21]) });
    entries.push(IfdEntry { tag: 50717, typ: 3, count: 3, blob: u16s(&[16384, 16384, 16384]) });
    entries.push(IfdEntry { tag: 50829, typ: 4, count: 4, blob: u32s(&[0, 0, h as u32, w as u32]) });
    entries.sort_by_key(|e| e.tag);

    let n_entries = entries.len();
    let ifd_off = 8usize;
    let after_ifd = ifd_off + 2 + n_entries * 12 + 4;
    let mut extra_cursor = after_ifd;
    let mut extra: Vec<u8> = Vec::new();
    let mut offsets: Vec<Option<u32>> = vec![None; n_entries];
    for (i, e) in entries.iter().enumerate() {
        if e.blob.len() > 4 {
            offsets[i] = Some(extra_cursor as u32);
            extra.extend_from_slice(&e.blob);
            if e.blob.len() % 2 == 1 {
                extra.push(0);
            }
            extra_cursor = after_ifd + extra.len();
        }
    }
    let strip_off = extra_cursor as u32;
    let mut out: Vec<u8> = Vec::with_capacity(strip_off as usize + data.len());
    out.extend_from_slice(b"II");
    put_u16(&mut out, 42);
    put_u32(&mut out, ifd_off as u32);
    put_u16(&mut out, n_entries as u16);
    for (i, e) in entries.iter().enumerate() {
        put_u16(&mut out, e.tag);
        put_u16(&mut out, e.typ);
        put_u32(&mut out, e.count);
        if let Some(off) = offsets[i] {
            put_u32(&mut out, off);
        } else if e.tag == 273 {
            put_u32(&mut out, strip_off);
        } else {
            let mut b = e.blob.clone();
            b.resize(4, 0);
            out.extend_from_slice(&b);
        }
    }
    put_u32(&mut out, 0); // next IFD
    debug_assert_eq!(out.len(), after_ifd);
    out.extend_from_slice(&extra);
    debug_assert_eq!(out.len(), strip_off as usize);
    out.extend_from_slice(&data);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_dng_roundtrip() {
        let (w, h) = (17usize, 9usize);
        let n = w * h;
        let r: Vec<f32> = (0..n).map(|i| i as f32 / n as f32).collect();
        let g: Vec<f32> = (0..n).map(|i| 1.0 - i as f32 / n as f32).collect();
        let b: Vec<f32> = (0..n).map(|i| ((i % w) as f32) / w as f32).collect();
        let dng = write_linear_dng(&r, &g, &b, w, h, "V2420").unwrap();
        match decode_dng(&dng).unwrap() {
            DngImage::Linear(l) => {
                assert_eq!((l.width, l.height), (w, h));
                for i in 0..n {
                    assert!((l.r[i] - r[i]).abs() < 2e-4);
                    assert!((l.g[i] - g[i]).abs() < 2e-4);
                    assert!((l.b[i] - b[i]).abs() < 2e-4);
                }
            }
            _ => panic!("expected linear DNG"),
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_dng(b"not a dng file").is_err());
        assert!(decode_dng(&[0u8; 8]).is_err());
    }
}
