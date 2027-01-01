//! Strict, versioned vcam XML preset schema (`<vcam_preset version="1">`).
//!
//! The same schema is parsed by the Rust/C engine and by the Kotlin UI. Missing
//! tags fall back to safe defaults and out-of-range values are clamped, so
//! hand-edited or older preset files never crash the app.

pub const SCHEMA_VERSION: u32 = 1;
pub const BAND_COUNT: usize = 8;
pub const BAND_NAMES: [&str; BAND_COUNT] =
    ["red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta"];

/// HSL hue band definitions: (centre degrees, flat half-width, falloff width).
pub const BAND_CENTERS: [f32; BAND_COUNT] = [0.0, 32.0, 60.0, 120.0, 180.0, 240.0, 285.0, 325.0];
pub const BAND_INNER: [f32; BAND_COUNT] = [20.0, 14.0, 14.0, 32.0, 26.0, 30.0, 20.0, 18.0];
pub const BAND_OUTER: [f32; BAND_COUNT] = [26.0, 24.0, 24.0, 30.0, 24.0, 26.0, 24.0, 24.0];

#[derive(Debug, Clone, PartialEq)]
pub struct CaptureParams {
    pub mode: String,
    pub burst_frames: u32,
    pub max_detail_frames: u32,
    pub zsl: bool,
    pub awb: bool,
    pub jw: bool,
    pub exposure_bias_ev: f32,
    pub raw: String,
    pub front: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DenoiseParams {
    pub luma: f32,
    pub chroma: f32,
    pub iso_ramp_start: f32,
    pub iso_ramp_end: f32,
    pub temporal: f32,
    pub deghost: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToneParams {
    pub exposure_ev: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub blacks: f32,
    pub whites: f32,
    pub shoulder: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WhiteBalanceParams {
    pub temperature: f32,
    pub tint: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HslShift {
    pub hue: f32,
    pub sat: f32,
    pub lum: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColorParams {
    pub vibrance: f32,
    pub saturation: f32,
    pub ccm: [f32; 9],
    pub hsl: [HslShift; BAND_COUNT],
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectsParams {
    pub halation: f32,
    pub halation_threshold: f32,
    pub halation_radius: f32,
    /// Radial vignette amount (0..1): darkens the corners of the frame.
    pub vignette: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetailParams {
    pub sharpen: f32,
    pub radius: f32,
    /// Local-contrast ("clarity") amount, 0..1. Edge-aware large-radius detail.
    pub clarity: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LutParams {
    pub file: String,
    pub strength: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputParams {
    pub format: String,
    pub jpeg_quality: u32,
    pub chroma_444: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub capture: CaptureParams,
    pub denoise: DenoiseParams,
    pub tone: ToneParams,
    pub white_balance: WhiteBalanceParams,
    pub color: ColorParams,
    pub tone_curve: Vec<[f32; 2]>,
    pub effects: EffectsParams,
    pub detail: DetailParams,
    pub lut: LutParams,
    pub output: OutputParams,
}

impl Default for CaptureParams {
    fn default() -> Self {
        Self {
            mode: "natural".into(),
            burst_frames: 5,
            max_detail_frames: 15,
            zsl: true,
            awb: true,
            jw: true,
            exposure_bias_ev: 0.0,
            raw: "auto".into(),
            front: "natural".into(),
        }
    }
}
impl Default for DenoiseParams {
    fn default() -> Self {
        Self { luma: 0.35, chroma: 0.55, iso_ramp_start: 1600.0, iso_ramp_end: 9600.0, temporal: 0.7, deghost: 1.0 }
    }
}
impl Default for ToneParams {
    fn default() -> Self {
        Self { exposure_ev: 0.0, contrast: 0.0, highlights: 0.0, shadows: 0.0, blacks: 0.0, whites: 0.0, shoulder: 0.86 }
    }
}
impl Default for WhiteBalanceParams {
    fn default() -> Self {
        Self { temperature: 0.0, tint: 0.0 }
    }
}
impl Default for ColorParams {
    fn default() -> Self {
        Self {
            vibrance: 0.0,
            saturation: 0.0,
            ccm: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            hsl: [HslShift::default(); BAND_COUNT],
        }
    }
}
impl Default for EffectsParams {
    fn default() -> Self {
        Self { halation: 0.0, halation_threshold: 0.85, halation_radius: 18.0, vignette: 0.0 }
    }
}
impl Default for DetailParams {
    fn default() -> Self {
        Self { sharpen: 0.4, radius: 1.2, clarity: 0.0 }
    }
}
impl Default for LutParams {
    fn default() -> Self {
        Self { file: "none".into(), strength: 0.0 }
    }
}
impl Default for OutputParams {
    fn default() -> Self {
        Self { format: "jpeg".into(), jpeg_quality: 97, chroma_444: true }
    }
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            id: "natural_clean".into(),
            name: "Natural Clean".into(),
            capture: CaptureParams::default(),
            denoise: DenoiseParams::default(),
            tone: ToneParams::default(),
            white_balance: WhiteBalanceParams::default(),
            color: ColorParams::default(),
            tone_curve: default_curve(),
            effects: EffectsParams::default(),
            detail: DetailParams::default(),
            lut: LutParams::default(),
            output: OutputParams::default(),
        }
    }
}

pub fn default_curve() -> Vec<[f32; 2]> {
    vec![[0.0, 0.0], [0.25, 0.25], [0.5, 0.5], [0.75, 0.75], [1.0, 1.0]]
}

fn clampi(v: i64, lo: i64, hi: i64) -> i64 {
    v.max(lo).min(hi)
}
fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() { v.max(lo).min(hi) } else { lo }
}

impl Preset {
    /// Clamp every value into its valid schema range and repair the tone curve.
    pub fn clamp(&mut self) {
        self.capture.burst_frames = clampi(self.capture.burst_frames as i64, 1, 30) as u32;
        self.capture.max_detail_frames = clampi(self.capture.max_detail_frames as i64, 1, 30) as u32;
        self.capture.exposure_bias_ev = clampf(self.capture.exposure_bias_ev, -3.0, 3.0);
        if self.capture.raw != "auto" && self.capture.raw != "off" {
            self.capture.raw = "auto".into();
        }
        if self.capture.front != "natural" && self.capture.front != "preset" {
            self.capture.front = "natural".into();
        }
        self.denoise.luma = clampf(self.denoise.luma, 0.0, 1.0);
        self.denoise.chroma = clampf(self.denoise.chroma, 0.0, 1.0);
        self.denoise.iso_ramp_start = clampf(self.denoise.iso_ramp_start, 100.0, 12800.0);
        self.denoise.iso_ramp_end = clampf(self.denoise.iso_ramp_end, self.denoise.iso_ramp_start + 100.0, 25600.0);
        self.denoise.temporal = clampf(self.denoise.temporal, 0.0, 1.0);
        self.denoise.deghost = clampf(self.denoise.deghost, 0.2, 3.0);

        self.tone.exposure_ev = clampf(self.tone.exposure_ev, -3.0, 3.0);
        self.tone.contrast = clampf(self.tone.contrast, -1.0, 1.0);
        self.tone.highlights = clampf(self.tone.highlights, -1.0, 1.0);
        self.tone.shadows = clampf(self.tone.shadows, -1.0, 1.0);
        self.tone.blacks = clampf(self.tone.blacks, -1.0, 1.0);
        self.tone.whites = clampf(self.tone.whites, -1.0, 1.0);
        self.tone.shoulder = clampf(self.tone.shoulder, 0.60, 0.98);

        self.white_balance.temperature = clampf(self.white_balance.temperature, -1.0, 1.0);
        self.white_balance.tint = clampf(self.white_balance.tint, -1.0, 1.0);

        self.color.vibrance = clampf(self.color.vibrance, -1.0, 1.0);
        self.color.saturation = clampf(self.color.saturation, -1.0, 1.0);
        for v in self.color.ccm.iter_mut() {
            *v = clampf(*v, -2.0, 2.0);
        }
        for b in self.color.hsl.iter_mut() {
            b.hue = clampf(b.hue, -1.0, 1.0);
            b.sat = clampf(b.sat, -1.0, 1.0);
            b.lum = clampf(b.lum, -1.0, 1.0);
        }

        self.effects.halation = clampf(self.effects.halation, 0.0, 1.0);
        self.effects.halation_threshold = clampf(self.effects.halation_threshold, 0.0, 1.0);
        self.effects.halation_radius = clampf(self.effects.halation_radius, 2.0, 64.0);
        self.effects.vignette = clampf(self.effects.vignette, 0.0, 1.0);

        self.detail.sharpen = clampf(self.detail.sharpen, 0.0, 1.0);
        self.detail.radius = clampf(self.detail.radius, 0.5, 3.0);
        self.detail.clarity = clampf(self.detail.clarity, 0.0, 1.0);

        self.lut.strength = clampf(self.lut.strength, 0.0, 1.0);
        if self.lut.file.is_empty() {
            self.lut.file = "none".into();
        }

        let fmt = self.output.format.to_ascii_lowercase();
        self.output.format = match fmt.as_str() {
            "jpeg" | "jpg" => "jpeg".into(),
            "png16" | "png" => "png16".into(),
            "dng" => "dng".into(),
            _ => "jpeg".into(),
        };
        self.output.jpeg_quality = clampi(self.output.jpeg_quality as i64, 60, 100) as u32;

        // Tone curve: clamp, sort, de-duplicate and ensure a monotone-ish shape.
        let mut pts: Vec<[f32; 2]> = self
            .tone_curve
            .iter()
            .map(|p| [clampf(p[0], 0.0, 1.0), clampf(p[1], 0.0, 1.0)])
            .collect();
        pts.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
        pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-4);
        if pts.len() < 2 {
            pts = default_curve();
        }
        if pts.len() > 16 {
            pts.truncate(16);
        }
        self.tone_curve = pts;
    }

    pub fn validate_and_normalize(xml: &str) -> Result<String, String> {
        let mut p = parse_preset(xml)?.0;
        p.clamp();
        Ok(p.to_xml())
    }

    pub fn to_xml(&self) -> String {
        let f = |v: f32| fmt_f32(v);
        let mut s = String::new();
        s.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        s.push_str(&format!(
            "<vcam_preset version=\"{}\" id=\"{}\" name=\"{}\">\n",
            self.version,
            xml_escape(&self.id),
            xml_escape(&self.name)
        ));
        let c = &self.capture;
        s.push_str(&format!(
            "  <capture mode=\"{}\" burst_frames=\"{}\" max_detail_frames=\"{}\" zsl=\"{}\" awb=\"{}\" jw=\"{}\" exposure_bias_ev=\"{}\" raw=\"{}\" front=\"{}\"/>\n",
            xml_escape(&c.mode), c.burst_frames, c.max_detail_frames, c.zsl, c.awb, c.jw, f(c.exposure_bias_ev), xml_escape(&c.raw), xml_escape(&c.front)
        ));
        let d = &self.denoise;
        s.push_str(&format!(
            "  <denoise luma=\"{}\" chroma=\"{}\" iso_ramp_start=\"{}\" iso_ramp_end=\"{}\" temporal=\"{}\" deghost=\"{}\"/>\n",
            f(d.luma), f(d.chroma), f(d.iso_ramp_start), f(d.iso_ramp_end), f(d.temporal), f(d.deghost)
        ));
        let t = &self.tone;
        s.push_str(&format!(
            "  <tone exposure_ev=\"{}\" contrast=\"{}\" highlights=\"{}\" shadows=\"{}\" blacks=\"{}\" whites=\"{}\" shoulder=\"{}\"/>\n",
            f(t.exposure_ev), f(t.contrast), f(t.highlights), f(t.shadows), f(t.blacks), f(t.whites), f(t.shoulder)
        ));
        s.push_str(&format!(
            "  <white_balance temperature=\"{}\" tint=\"{}\"/>\n",
            f(self.white_balance.temperature), f(self.white_balance.tint)
        ));
        let col = &self.color;
        s.push_str(&format!(
            "  <color vibrance=\"{}\" saturation=\"{}\">\n",
            f(col.vibrance), f(col.saturation)
        ));
        let m = &col.ccm;
        s.push_str(&format!(
            "    <ccm r00=\"{}\" r01=\"{}\" r02=\"{}\" r10=\"{}\" r11=\"{}\" r12=\"{}\" r20=\"{}\" r21=\"{}\" r22=\"{}\"/>\n",
            f(m[0]), f(m[1]), f(m[2]), f(m[3]), f(m[4]), f(m[5]), f(m[6]), f(m[7]), f(m[8])
        ));
        let mut hsl = String::from("    <hsl");
        for (i, name) in BAND_NAMES.iter().enumerate() {
            let b = &col.hsl[i];
            hsl.push_str(&format!(
                " {n}_hue=\"{}\" {n}_sat=\"{}\" {n}_lum=\"{}\"",
                f(b.hue), f(b.sat), f(b.lum), n = name
            ));
        }
        hsl.push_str("/>\n  </color>\n");
        s.push_str(&hsl);
        s.push_str("  <tone_curve>\n");
        for p in &self.tone_curve {
            s.push_str(&format!("    <point x=\"{}\" y=\"{}\"/>\n", f(p[0]), f(p[1])));
        }
        s.push_str("  </tone_curve>\n");
        s.push_str(&format!(
            "  <effects halation=\"{}\" halation_threshold=\"{}\" halation_radius=\"{}\" vignette=\"{}\"/>\n",
            f(self.effects.halation), f(self.effects.halation_threshold), f(self.effects.halation_radius), f(self.effects.vignette)
        ));
        s.push_str(&format!(
            "  <detail sharpen=\"{}\" radius=\"{}\" clarity=\"{}\"/>\n",
            f(self.detail.sharpen), f(self.detail.radius), f(self.detail.clarity)
        ));
        s.push_str(&format!(
            "  <lut file=\"{}\" strength=\"{}\"/>\n",
            xml_escape(&self.lut.file), f(self.lut.strength)
        ));
        s.push_str(&format!(
            "  <output format=\"{}\" jpeg_quality=\"{}\" chroma_444=\"{}\"/>\n",
            xml_escape(&self.output.format), self.output.jpeg_quality, self.output.chroma_444
        ));
        s.push_str("</vcam_preset>\n");
        s
    }
}

fn fmt_f32(v: f32) -> String {
    if !v.is_finite() {
        return "0.0".into();
    }
    let s = format!("{:.4}", v);
    let s = s.trim_end_matches('0');
    if let Some(stripped) = s.strip_suffix('.') {
        format!("{stripped}.0")
    } else {
        s.to_string()
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

// ---------------------------------------------------------------------------
// Tiny self-contained XML reader (elements + attributes, text ignored)
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, Default)]
struct Elem {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Elem>,
}

impl Elem {
    fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn child(&self, name: &str) -> Option<&Elem> {
        self.children.iter().find(|c| c.name == name)
    }
}

fn parse_elem(input: &str, pos: &mut usize, depth: usize) -> Result<Elem, String> {
    if depth > 24 {
        return Err("xml nesting too deep".into());
    }
    let bytes = input.as_bytes();
    // find '<'
    loop {
        while *pos < bytes.len() && bytes[*pos] != b'<' {
            *pos += 1;
        }
        if *pos >= bytes.len() {
            return Err("unexpected end of xml".into());
        }
        if input[*pos..].starts_with("<!--") {
            match input[*pos..].find("-->") {
                Some(k) => *pos += k + 3,
                None => return Err("unterminated comment".into()),
            }
            continue;
        }
        if input[*pos..].starts_with("<?") || input[*pos..].starts_with("<!") {
            match input[*pos..].find('>') {
                Some(k) => *pos += k + 1,
                None => return Err("unterminated declaration".into()),
            }
            continue;
        }
        break;
    }
    *pos += 1; // consume '<'
    if *pos < bytes.len() && bytes[*pos] == b'/' {
        return Err("unexpected closing tag".into());
    }
    // tag name
    let start = *pos;
    while *pos < bytes.len() && !bytes[*pos].is_ascii_whitespace() && bytes[*pos] != b'>' && bytes[*pos] != b'/' {
        *pos += 1;
    }
    let name = input[start..*pos].to_string();
    if name.is_empty() {
        return Err("empty tag name".into());
    }
    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
        if *pos >= bytes.len() {
            return Err(format!("unterminated tag <{name}>"));
        }
        match bytes[*pos] {
            b'>' => {
                *pos += 1;
                break;
            }
            b'/' => {
                self_closing = true;
                *pos += 1;
                if *pos < bytes.len() && bytes[*pos] == b'>' {
                    *pos += 1;
                    break;
                }
                return Err(format!("malformed self-closing tag <{name}>"));
            }
            _ => {
                let ks = *pos;
                while *pos < bytes.len() && bytes[*pos] != b'=' && !bytes[*pos].is_ascii_whitespace() && bytes[*pos] != b'>' {
                    *pos += 1;
                }
                let key = input[ks..*pos].to_string();
                while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
                    *pos += 1;
                }
                if *pos >= bytes.len() || bytes[*pos] != b'=' {
                    return Err(format!("expected '=' after attribute {key} in <{name}>"));
                }
                *pos += 1;
                while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
                    *pos += 1;
                }
                if *pos >= bytes.len() || (bytes[*pos] != b'"' && bytes[*pos] != b'\'') {
                    return Err(format!("expected quoted value for attribute {key} in <{name}>"));
                }
                let quote = bytes[*pos];
                *pos += 1;
                let vs = *pos;
                while *pos < bytes.len() && bytes[*pos] != quote {
                    *pos += 1;
                }
                if *pos >= bytes.len() {
                    return Err(format!("unterminated value for attribute {key} in <{name}>"));
                }
                let val = xml_unescape(&input[vs..*pos]);
                *pos += 1;
                attrs.push((key, val));
            }
        }
    }
    let mut elem = Elem { name, attrs, children: Vec::new() };
    if self_closing {
        return Ok(elem);
    }
    loop {
        // skip text until next tag
        while *pos < bytes.len() && bytes[*pos] != b'<' {
            *pos += 1;
        }
        if *pos >= bytes.len() {
            return Err(format!("missing closing tag for <{}>", elem.name));
        }
        if input[*pos..].starts_with("<!--") {
            match input[*pos..].find("-->") {
                Some(k) => *pos += k + 3,
                None => return Err("unterminated comment".into()),
            }
            continue;
        }
        if input[*pos..].starts_with("</") {
            *pos += 2;
            let cs = *pos;
            while *pos < bytes.len() && bytes[*pos] != b'>' {
                *pos += 1;
            }
            let cname = input[cs..*pos].trim();
            if *pos >= bytes.len() {
                return Err(format!("unterminated closing tag for <{}>", elem.name));
            }
            *pos += 1;
            if cname != elem.name {
                return Err(format!("mismatched closing tag </{cname}> for <{}>", elem.name));
            }
            return Ok(elem);
        }
        let child = parse_elem(input, pos, depth + 1)?;
        elem.children.push(child);
    }
}

fn parse_tree(xml: &str) -> Result<Elem, String> {
    let mut pos = 0usize;
    parse_elem(xml, &mut pos, 0)
}

fn parse_bool(s: &str, default: bool) -> bool {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => true,
        "false" | "0" | "no" | "off" => false,
        _ => default,
    }
}
fn get_f32(e: &Elem, k: &str, default: f32) -> f32 {
    e.attr(k).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(default)
}
fn get_u32(e: &Elem, k: &str, default: u32) -> u32 {
    e.attr(k).and_then(|v| v.trim().parse::<i64>().ok()).map(|v| v.max(0) as u32).unwrap_or(default)
}
fn get_bool(e: &Elem, k: &str, default: bool) -> bool {
    e.attr(k).map(|v| parse_bool(v, default)).unwrap_or(default)
}
fn get_str(e: &Elem, k: &str, default: &str) -> String {
    e.attr(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
}

/// Parse a preset XML document. Returns the preset (already clamped) plus warnings.
pub fn parse_preset(xml: &str) -> Result<(Preset, Vec<String>), String> {
    let root = parse_tree(xml)?;
    if root.name != "vcam_preset" {
        return Err(format!("root element must be <vcam_preset>, found <{}>", root.name));
    }
    let mut warnings = Vec::new();
    let version = match root.attr("version").and_then(|v| v.trim().parse::<u32>().ok()) {
        Some(v) => v,
        None => {
            warnings.push("missing version attribute, assuming version 1".into());
            1
        }
    };
    if version != SCHEMA_VERSION {
        return Err(format!("unsupported vcam_preset version {version} (expected {SCHEMA_VERSION})"));
    }
    let mut p = Preset { version: SCHEMA_VERSION, ..Preset::default() };
    p.id = get_str(&root, "id", "custom");
    p.name = get_str(&root, "name", "Custom");

    if let Some(e) = root.child("capture") {
        p.capture.mode = get_str(e, "mode", &p.capture.mode);
        p.capture.burst_frames = get_u32(e, "burst_frames", p.capture.burst_frames);
        p.capture.max_detail_frames = get_u32(e, "max_detail_frames", p.capture.max_detail_frames);
        p.capture.zsl = get_bool(e, "zsl", p.capture.zsl);
        p.capture.awb = get_bool(e, "awb", p.capture.awb);
        p.capture.jw = get_bool(e, "jw", p.capture.jw);
        p.capture.exposure_bias_ev = get_f32(e, "exposure_bias_ev", p.capture.exposure_bias_ev);
        p.capture.raw = get_str(e, "raw", &p.capture.raw);
        p.capture.front = get_str(e, "front", &p.capture.front);
    } else {
        warnings.push("missing <capture>, using defaults".into());
    }
    if let Some(e) = root.child("denoise") {
        p.denoise.luma = get_f32(e, "luma", p.denoise.luma);
        p.denoise.chroma = get_f32(e, "chroma", p.denoise.chroma);
        p.denoise.iso_ramp_start = get_f32(e, "iso_ramp_start", p.denoise.iso_ramp_start);
        p.denoise.iso_ramp_end = get_f32(e, "iso_ramp_end", p.denoise.iso_ramp_end);
        p.denoise.temporal = get_f32(e, "temporal", p.denoise.temporal);
        p.denoise.deghost = get_f32(e, "deghost", p.denoise.deghost);
    }
    if let Some(e) = root.child("tone") {
        p.tone.exposure_ev = get_f32(e, "exposure_ev", p.tone.exposure_ev);
        p.tone.contrast = get_f32(e, "contrast", p.tone.contrast);
        p.tone.highlights = get_f32(e, "highlights", p.tone.highlights);
        p.tone.shadows = get_f32(e, "shadows", p.tone.shadows);
        p.tone.blacks = get_f32(e, "blacks", p.tone.blacks);
        p.tone.whites = get_f32(e, "whites", p.tone.whites);
        p.tone.shoulder = get_f32(e, "shoulder", p.tone.shoulder);
    }
    if let Some(e) = root.child("white_balance") {
        p.white_balance.temperature = get_f32(e, "temperature", p.white_balance.temperature);
        p.white_balance.tint = get_f32(e, "tint", p.white_balance.tint);
    }
    if let Some(e) = root.child("color") {
        p.color.vibrance = get_f32(e, "vibrance", p.color.vibrance);
        p.color.saturation = get_f32(e, "saturation", p.color.saturation);
        if let Some(ccm) = e.child("ccm") {
            let keys = ["r00", "r01", "r02", "r10", "r11", "r12", "r20", "r21", "r22"];
            for (i, k) in keys.iter().enumerate() {
                p.color.ccm[i] = get_f32(ccm, k, p.color.ccm[i]);
            }
        }
        if let Some(hsl) = e.child("hsl") {
            for (i, name) in BAND_NAMES.iter().enumerate() {
                p.color.hsl[i].hue = get_f32(hsl, &format!("{name}_hue"), 0.0);
                p.color.hsl[i].sat = get_f32(hsl, &format!("{name}_sat"), 0.0);
                p.color.hsl[i].lum = get_f32(hsl, &format!("{name}_lum"), 0.0);
            }
        }
    }
    if let Some(curve) = root.child("tone_curve") {
        let mut pts = Vec::new();
        for pt in &curve.children {
            if pt.name == "point" {
                if let (Some(x), Some(y)) = (pt.attr("x"), pt.attr("y")) {
                    if let (Ok(xv), Ok(yv)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>()) {
                        pts.push([xv, yv]);
                    }
                }
            }
        }
        if !pts.is_empty() {
            p.tone_curve = pts;
        }
    }
    if let Some(e) = root.child("effects") {
        p.effects.halation = get_f32(e, "halation", p.effects.halation);
        p.effects.halation_threshold = get_f32(e, "halation_threshold", p.effects.halation_threshold);
        p.effects.halation_radius = get_f32(e, "halation_radius", p.effects.halation_radius);
        p.effects.vignette = get_f32(e, "vignette", p.effects.vignette);
    }
    if let Some(e) = root.child("detail") {
        p.detail.sharpen = get_f32(e, "sharpen", p.detail.sharpen);
        p.detail.radius = get_f32(e, "radius", p.detail.radius);
        p.detail.clarity = get_f32(e, "clarity", p.detail.clarity);
    }
    if let Some(e) = root.child("lut") {
        p.lut.file = get_str(e, "file", &p.lut.file);
        p.lut.strength = get_f32(e, "strength", p.lut.strength);
    }
    if let Some(e) = root.child("output") {
        p.output.format = get_str(e, "format", &p.output.format);
        p.output.jpeg_quality = get_u32(e, "jpeg_quality", p.output.jpeg_quality);
        p.output.chroma_444 = get_bool(e, "chroma_444", p.output.chroma_444);
    }
    for ch in &root.children {
        if !matches!(
            ch.name.as_str(),
            "capture" | "denoise" | "tone" | "white_balance" | "color" | "tone_curve" | "effects" | "detail" | "lut" | "output"
        ) {
            warnings.push(format!("unknown element <{}> ignored", ch.name));
        }
    }
    p.clamp();
    Ok((p, warnings))
}

/// Lenient loader used by the engine: any failure falls back to the default preset.
pub fn load_or_default(xml: &str) -> Preset {
    match parse_preset(xml) {
        Ok((p, _)) => p,
        Err(_) => Preset::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_roundtrip_is_stable() {
        let p = Preset::default();
        let xml = p.to_xml();
        let p2 = parse_preset(&xml).unwrap().0;
        assert_eq!(p, p2);
    }

    #[test]
    fn missing_tags_get_defaults() {
        let xml = r#"<vcam_preset version="1" name="Sparse"><tone exposure_ev="0.5"/></vcam_preset>"#;
        let (p, _) = parse_preset(xml).unwrap();
        assert_eq!(p.name, "Sparse");
        assert!((p.tone.exposure_ev - 0.5).abs() < 1e-6);
        assert_eq!(p.capture.burst_frames, 5);
        assert_eq!(p.tone_curve.len(), 5);
    }

    #[test]
    fn out_of_range_values_clamped() {
        let xml = r#"<vcam_preset version="1"><capture burst_frames="999"/><tone contrast="5.0" shoulder="0.1"/><output jpeg_quality="500" format="BMP"/></vcam_preset>"#;
        let p = parse_preset(xml).unwrap().0;
        assert_eq!(p.capture.burst_frames, 30);
        assert_eq!(p.tone.contrast, 1.0);
        assert_eq!(p.tone.shoulder, 0.6);
        assert_eq!(p.output.jpeg_quality, 100);
        assert_eq!(p.output.format, "jpeg");
    }

    #[test]
    fn wrong_root_or_version_is_error() {
        assert!(parse_preset("<foo/>").is_err());
        assert!(parse_preset(r#"<vcam_preset version="9"/>"#).is_err());
        assert!(parse_preset("<vcam_preset").is_err());
    }

    #[test]
    fn vignette_roundtrips() {
        let xml = r#"<vcam_preset version="1"><effects halation="0.1" vignette="0.35"/></vcam_preset>"#;
        let p = parse_preset(xml).unwrap().0;
        assert!((p.effects.vignette - 0.35).abs() < 1e-6);
        let xml2 = p.to_xml();
        let p2 = parse_preset(&xml2).unwrap().0;
        assert!((p2.effects.vignette - 0.35).abs() < 1e-6);
    }

    #[test]
    fn entities_and_curve_points() {
        let xml = r#"<vcam_preset version="1" name="A &amp; B"><tone_curve><point x="1.0" y="1.0"/><point x="0.0" y="0.0"/><point x="0.4" y="0.5"/></tone_curve></vcam_preset>"#;
        let p = parse_preset(xml).unwrap().0;
        assert_eq!(p.name, "A & B");
        assert_eq!(p.tone_curve.len(), 3);
        assert!((p.tone_curve[1][0] - 0.4).abs() < 1e-6);
    }
}
