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
    let n_entries = t.u16(ifd_off)? as usize;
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
            let v = t.values_u32(e, typ, cnt.min(1))?;
            Ok(*v.first().unwrap_or(&0))
        } else {
            default.ok_or_else(|| format!("missing required TIFF tag {tag}"))
        }
    };
    let width = get_u32_1(256, None)? as usize;
    let height = get_u32_1(257, None)? as usize;
    let compression = get_u32_1(259, Some(1))?;
    if compression != 1 {
        return Err(format!("compressed DNG (Compression={compression}) is not supported; export an uncompressed DNG"));
    }
    let photo = get_u32_1(262, None)?;
    let spp = get_u32_1(277, Some(1))? as usize;
    if tags.contains_key(&324) {
        return Err("tiled DNG layout is not supported (strip layout only)".into());
    }
    // strips
    let strip_offsets = match tags.get(&273) {
        Some(&(e, typ, cnt)) => t.values_u32(e, typ, cnt)?,
        None => return Err("DNG has no StripOffsets".into()),
    };
    let strip_counts = match tags.get(&279) {
        Some(&(e, typ, cnt)) => t.values_u32(e, typ, cnt)?,
        None => return Err("DNG has no StripByteCounts".into()),
    };
    let mut raw_bytes = Vec::with_capacity(width * height * spp * 2);
    for (i, off) in strip_offsets.iter().enumerate() {
        let cnt = *strip_counts.get(i).unwrap_or(&0) as usize;
        let off = *off as usize;
        if off + cnt > bytes.len() {
            return Err("DNG strip out of bounds".into());
        }
        raw_bytes.extend_from_slice(&bytes[off..off + cnt]);
    }
    if raw_bytes.len() < width * height * spp * 2 {
        return Err(format!("DNG pixel data too short ({} < {})", raw_bytes.len(), width * height * spp * 2));
    }
    let read_u16 = |i: usize| -> u16 {
        let b = &raw_bytes[i * 2..i * 2 + 2];
        if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }
    };

    match photo {
        32803 => {
            // CFA
            if spp != 1 {
                return Err("CFA DNG must have SamplesPerPixel=1".into());
            }
            let mut cfa = 0u8;
            if let Some(&(e, typ, cnt)) = tags.get(&33422) {
                let pat = t.values_u32(e, typ, cnt)?;
                let key = pat.iter().take(4).map(|&v| v as u8).collect::<Vec<u8>>();
                cfa = match key.as_slice() {
                    [0, 1, 1, 2] => 0,
                    [1, 0, 2, 1] => 1,
                    [1, 2, 0, 1] => 2,
                    [2, 1, 1, 0] => 3,
                    _ => return Err("unsupported CFA pattern (expected RGGB/GRBG/GBRG/BGGR)".into()),
                };
            }
            let mut black = 0.0f32;
            if let Some(&(e, typ, cnt)) = tags.get(&50714) {
                if typ == 5 || typ == 10 {
                    let v = t.values_rational(e, typ, cnt)?;
                    black = (v.iter().sum::<f64>() / v.len().max(1) as f64) as f32;
                } else {
                    let v = t.values_u32(e, typ, cnt)?;
                    black = (v.iter().sum::<u32>() as f64 / v.len().max(1) as f64) as f32;
                }
            } else if let Some(&(e, typ, cnt)) = tags.get(&50713) {
                // BlackLevelRepeatDim + BlackLevel
                if let Some(&(be, btyp, bcnt)) = tags.get(&50714) {
                    let _ = (e, typ, cnt);
                    if btyp == 5 || btyp == 10 {
                        let v = t.values_rational(be, btyp, bcnt)?;
                        black = (v.iter().sum::<f64>() / v.len().max(1) as f64) as f32;
                    } else {
                        let v = t.values_u32(be, btyp, bcnt)?;
                        black = (v.iter().sum::<u32>() as f64 / v.len().max(1) as f64) as f32;
                    }
                }
            }
            let white = if let Some(&(e, typ, cnt)) = tags.get(&42113) {
                let v = if typ == 5 || typ == 10 { t.values_rational(e, typ, cnt)? } else { t.values_u32(e, typ, cnt)?.into_iter().map(|x| x as f64).collect() };
                *v.first().unwrap_or(&65535.0) as f32
            } else {
                65535.0
            };
            let mut wb = [1.0f32; 3];
            if let Some(&(e, typ, cnt)) = tags.get(&50728) {
                if (typ == 5 || typ == 10) && cnt >= 3 {
                    let v = t.values_rational(e, typ, cnt)?;
                    if v[0] > 0.0 && v[1] > 0.0 && v[2] > 0.0 {
                        wb = [(v[1] / v[0]) as f32, 1.0, (v[1] / v[2]) as f32];
                    }
                }
            }
            let mut ccm = [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            if let Some(&(e, typ, cnt)) = tags.get(&50721) {
                if (typ == 10 || typ == 5) && cnt >= 9 {
                    let v = t.values_rational(e, typ, cnt)?;
                    for i in 0..9 {
                        ccm[i] = v[i] as f32;
                    }
                }
            }
            let mut raw16 = Vec::with_capacity(width * height);
            for i in 0..width * height {
                raw16.push(read_u16(i));
            }
            Ok(DngImage::Cfa(DngCfa { width, height, cfa, raw16, black, white: white.max(black + 1.0), wb, ccm }))
        }
        34892 => {
            if spp != 3 {
                return Err("LinearRaw DNG must have SamplesPerPixel=3".into());
            }
            let n = width * height;
            let mut r = vec![0.0f32; n];
            let mut g = vec![0.0f32; n];
            let mut b = vec![0.0f32; n];
            let inv = 1.0 / 65535.0;
            for i in 0..n {
                r[i] = read_u16(i * 3) as f32 * inv;
                g[i] = read_u16(i * 3 + 1) as f32 * inv;
                b[i] = read_u16(i * 3 + 2) as f32 * inv;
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
    let mut data = Vec::with_capacity(n * 6);
    for i in 0..n {
        for v in [r[i], g[i], b[i]] {
            let q = (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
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
    entries.push(IfdEntry { tag: 50717, typ: 3, count: 3, blob: u16s(&[65535, 65535, 65535]) });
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
