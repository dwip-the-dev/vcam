//! vcam computational photography engine (Rust + C/NEON).
//!
//! * `merge`   — streaming online multi-frame RAW burst merge (HDR + temporal denoise + deghost)
//! * `align`   — pyramid registration + Lucas-Kanade sub-pixel refinement + sharpness scoring
//! * `color`   — post-merge tone mapping, HSL/CCM colour science, halation, 3D LUT
//! * `xml_preset` — strict versioned `<vcam_preset version="1">` schema
//! * `front`   — crash-proof single-frame YUV_420_888 path
//! * `preview` — Preset Studio live grading session

pub mod align;
pub mod color;
pub mod f16;
pub mod ffi;
pub mod front;
pub mod imageio;
pub mod linear;
pub mod merge;
pub mod par;
pub mod preview;
pub mod timing;
pub mod xml_preset;

#[cfg(target_os = "android")]
pub mod jni_api;

pub fn engine_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Return the canonical default preset XML (used by the UI when no preset exists).
pub fn default_preset_xml() -> String {
    xml_preset::Preset::default().to_xml()
}
