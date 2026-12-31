//! Timing and logging helpers shared by the CLI and the Android JNI layer.

#[derive(Debug, Clone, Default)]
pub struct Timings {
    pub align_ms: f64,
    pub merge_ms: f64,
    pub finish_decode_ms: f64,
    pub denoise_ms: f64,
    pub color_ms: f64,
    pub encode_ms: f64,
    pub frames_accepted: u32,
    pub frames_rejected: u32,
}

impl Timings {
    pub fn engine_total_ms(&self) -> f64 {
        self.align_ms + self.merge_ms + self.finish_decode_ms + self.denoise_ms + self.color_ms + self.encode_ms
    }

    /// Structured single-line timing report (grepped by scripts/adb_test.sh).
    pub fn format_line(&self, stage: &str) -> String {
        format!(
            "VCAM_TIMING stage={} align_ms={:.1} merge_ms={:.1} denoise_ms={:.1} color_ms={:.1} encode_ms={:.1} engine_ms={:.1} frames_accepted={} frames_rejected={}",
            stage,
            self.align_ms,
            self.merge_ms,
            self.denoise_ms,
            self.color_ms,
            self.encode_ms,
            self.engine_total_ms(),
            self.frames_accepted,
            self.frames_rejected
        )
    }
}

/// Log a line to logcat on Android, stderr elsewhere.
pub fn vcam_log(msg: &str) {
    #[cfg(target_os = "android")]
    {
        use std::ffi::CString;
        use std::os::raw::c_char;
        extern "C" {
            fn __android_log_write(prio: i32, tag: *const c_char, text: *const c_char) -> i32;
        }
        if let (Ok(c), Ok(tag)) = (CString::new(msg), CString::new("vcam")) {
            unsafe {
                __android_log_write(4 /* INFO */, tag.as_ptr(), c.as_ptr());
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        eprintln!("[vcam] {msg}");
    }
}

fn stats_slot() -> &'static std::sync::Mutex<String> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(String::from("{}")))
}

/// Store the JSON stats of the most recent finished capture (Diagnostics UI).
pub fn set_last_stats(json: String) {
    if let Ok(mut slot) = stats_slot().lock() {
        *slot = json;
    }
}

/// Read the JSON stats of the most recent finished capture.
pub fn last_stats() -> String {
    stats_slot().lock().map(|s| s.clone()).unwrap_or_else(|_| "{}".to_string())
}

#[inline]
pub fn now_ms() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}
