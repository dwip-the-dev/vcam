//! JNI entrypoints for `com.dwip.vcam.engine.NativeEngine` (Android only).

use jni::objects::{JByteArray, JClass, JFloatArray, JObject, JObjectArray, JString};
use jni::sys::{jboolean, jbyteArray, jfloat, jint, jlong, jstring};
use jni::JNIEnv;
use std::panic::{catch_unwind, AssertUnwindSafe};

use crate::align::cfa_from_str;
use crate::front::process_front_yuv;
use crate::merge::{BurstConfig, BurstSession, FrameMeta, FrameStatus, OutputOptions};
use crate::preview::{preview_grade_image, PreviewSession};
use crate::xml_preset::{parse_preset, Preset};

fn panic_msg(p: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() { (*s).to_string() }
    else if let Some(s) = p.downcast_ref::<String>() { s.clone() }
    else { "unknown panic".to_string() }
}

fn jstr(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s).map(|v| String::from(v)).map_err(|e| format!("jni string: {e}"))
}
fn jstr_opt(env: &mut JNIEnv, s: &JString) -> String {
    jstr(env, s).unwrap_or_default()
}
fn opt_dir(s: String) -> Option<String> {
    if s.trim().is_empty() { None } else { Some(s) }
}
fn throw(env: &mut JNIEnv, msg: &str) {
    let _ = env.throw_new("java/lang/RuntimeException", msg);
}
fn bytes_out(env: &mut JNIEnv, data: &[u8]) -> jbyteArray {
    match env.byte_array_from_slice(data) {
        Ok(a) => a.into_raw(),
        Err(e) => {
            throw(env, &format!("failed to allocate java byte array: {e}"));
            std::ptr::null_mut()
        }
    }
}
fn string_out(env: &mut JNIEnv, s: &str) -> jstring {
    match env.new_string(s) {
        Ok(v) => v.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn parse_ccm(env: &mut JNIEnv, ccm: &JFloatArray) -> Result<[f32; 9], String> {
    let mut buf = [0.0f32; 9];
    let len = env.get_array_length(ccm).map_err(|e| format!("ccm length: {e}"))? as usize;
    if len < 9 {
        return Err("ccm must have 9 floats".into());
    }
    env.get_float_array_region(ccm, 0, &mut buf).map_err(|e| format!("ccm read: {e}"))?;
    Ok(buf)
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeVersion<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    string_out(&mut env, crate::engine_version())
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeEngineInfo<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    let info = serde_json::json!({
        "name": "vcam_engine",
        "version": crate::engine_version(),
        "arch": std::env::consts::ARCH,
        "os": std::env::consts::OS,
        "threads": crate::par::num_threads(),
        "schema_version": crate::xml_preset::SCHEMA_VERSION,
        "features": [
            "raw16_streaming_merge", "pyramid_sad_registration", "luma_lk_subpixel", "sharp_frame_selection",
            "per_pixel_deghost", "iso_aware_denoise", "split_chroma_denoise", "edge_aware_detail", "clarity",
            "hdr_exposure_fusion", "highlight_reconstruction", "halation", "hsl_bands", "ccm",
            "cube_lut_tetrahedral", "dng_master", "png16", "jpeg444", "front_yuv_safe", "studio_preview"
        ]
    });
    string_out(&mut env, &info.to_string())
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeLastStats<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    string_out(&mut env, &crate::timing::last_stats())
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeDefaultPreset<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jstring {
    string_out(&mut env, &crate::default_preset_xml())
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeValidatePreset<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    xml: JString<'local>,
) -> jstring {
    let res = catch_unwind(AssertUnwindSafe(|| {
        let text = jstr(&mut env, &xml)?;
        Preset::validate_and_normalize(&text)
    }));
    match res {
        Ok(Ok(canonical)) => string_out(&mut env, &canonical),
        Ok(Err(e)) => string_out(&mut env, &format!("ERROR: {e}")),
        Err(e) => string_out(&mut env, &format!("ERROR: native panic while validating preset: {}", panic_msg(e))),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeBurstCreate<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    width: jint,
    height: jint,
    cfa: jint,
    black: jfloat,
    white: jfloat,
    ccm: JFloatArray<'local>,
    preset_xml: JString<'local>,
    lut_dir: JString<'local>,
    bracket: jboolean,
    zoom: jfloat,
) -> jlong {
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<jlong, String> {
        let ccm = parse_ccm(&mut env, &ccm)?;
        let xml = jstr(&mut env, &preset_xml)?;
        let lut = opt_dir(jstr_opt(&mut env, &lut_dir));
        let (preset, _) = match parse_preset(&xml) {
            Ok(v) => v,
            Err(e) => {
                crate::timing::vcam_log(&format!("preset parse failed, using defaults: {e}"));
                (Preset::default(), Vec::new())
            }
        };
        if !(0..=3).contains(&cfa) {
            return Err(format!("invalid cfa {cfa}"));
        }
        let cfg = BurstConfig {
            width: width.max(0) as usize,
            height: height.max(0) as usize,
            cfa: cfa as u8,
            black,
            white,
            ccm,
            preset,
            lut_dir: lut,
            bracket: bracket != 0,
            zoom,
        };
        let session = BurstSession::new(cfg)?;
        Ok(Box::into_raw(Box::new(session)) as jlong)
    }));
    match res {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => {
            throw(&mut env, &e);
            0
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativeBurstCreate: {}", panic_msg(e)));
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeBurstAddFrame<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    raw: JByteArray<'local>,
    iso: jfloat,
    exposure_ns: jlong,
    wb_r: jfloat,
    wb_g: jfloat,
    wb_b: jfloat,
) -> jint {
    if handle == 0 {
        throw(&mut env, "invalid session handle");
        return 0;
    }
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<jint, String> {
        let data = env.convert_byte_array(&raw).map_err(|e| format!("raw frame read: {e}"))?;
        let session = unsafe { &mut *(handle as *mut BurstSession) };
        let rep = session.add_frame(
            &data,
            FrameMeta { iso, exposure_ns: exposure_ns as f32, wb: [wb_r, wb_g, wb_b] },
        )?;
        crate::timing::vcam_log(&format!(
            "VCAM_FRAME status={:?} shift=({:.2},{:.2}) conf={:.2} sharpness={:.3} align_ms={:.1} merge_ms={:.1}",
            rep.status, rep.shift_px[0], rep.shift_px[1], rep.confidence, rep.sharpness, rep.align_ms, rep.merge_ms
        ));
        Ok(match rep.status {
            FrameStatus::Reference | FrameStatus::Accumulated => 1,
            FrameStatus::RejectedBlurry => 2,
            FrameStatus::RejectedUnaligned => 3,
        })
    }));
    match res {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            throw(&mut env, &e);
            0
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativeBurstAddFrame: {}", panic_msg(e)));
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeBurstFinish<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    format: JString<'local>,
    jpeg_quality: jint,
    rotate_cw: jint,
) -> jbyteArray {
    if handle == 0 {
        throw(&mut env, "invalid session handle");
        return std::ptr::null_mut();
    }
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>, String> {
        let session = unsafe { Box::from_raw(handle as *mut BurstSession) };
        let fmt = jstr(&mut env, &format)?;
        let opts = OutputOptions {
            format: if fmt.trim().is_empty() { "jpeg".to_string() } else { fmt },
            jpeg_quality: jpeg_quality.clamp(60, 100) as u32,
            chroma_444: true,
            rotate_cw: rotate_cw.max(0) as u32,
        };
        let fin = session.finish(opts)?;
        crate::timing::vcam_log(&format!(
            "VCAM_RESULT format={} width={} height={} sharpest_frame={} bracket={} bytes={}",
            fin.format, fin.width, fin.height, fin.sharpest_frame, fin.bracket_mode, fin.bytes.len()
        ));
        Ok(fin.bytes)
    }));
    match res {
        Ok(Ok(bytes)) => bytes_out(&mut env, &bytes),
        Ok(Err(e)) => {
            throw(&mut env, &e);
            std::ptr::null_mut()
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativeBurstFinish: {}", panic_msg(e)));
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeBurstDestroy<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    if handle != 0 {
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            drop(Box::from_raw(handle as *mut BurstSession));
        }));
    }
}

/// Convenience one-shot entrypoint `process_rear_burst` (the streaming handle
/// API above is preferred on device so frames are never all alive at once).
#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeProcessRearBurst<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    frames: JObjectArray<'local>,
    metas: JFloatArray<'local>,
    width: jint,
    height: jint,
    cfa: jint,
    black: jfloat,
    white: jfloat,
    ccm: JFloatArray<'local>,
    preset_xml: JString<'local>,
    lut_dir: JString<'local>,
    zoom: jfloat,
    format: JString<'local>,
    jpeg_quality: jint,
    bracket: jboolean,
) -> jbyteArray {
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>, String> {
        let nframes = env.get_array_length(&frames).map_err(|e| format!("frames length: {e}"))? as usize;
        if nframes == 0 {
            return Err("no frames supplied".into());
        }
        let ccm = parse_ccm(&mut env, &ccm)?;
        let xml = jstr(&mut env, &preset_xml)?;
        let lut = opt_dir(jstr_opt(&mut env, &lut_dir));
        let (preset, _) = parse_preset(&xml).unwrap_or_else(|_| (Preset::default(), Vec::new()));
        let mut meta_vals = vec![0.0f32; nframes * 5];
        env.get_float_array_region(&metas, 0, &mut meta_vals).map_err(|e| format!("meta read: {e}"))?;
        let cfg = BurstConfig {
            width: width.max(0) as usize,
            height: height.max(0) as usize,
            cfa: cfa.clamp(0, 3) as u8,
            black,
            white,
            ccm,
            preset,
            lut_dir: lut,
            bracket: bracket != 0,
            zoom,
        };
        let mut session = BurstSession::new(cfg)?;
        for i in 0..nframes {
            let obj: JObject = env.get_object_array_element(&frames, i as i32).map_err(|e| format!("frame {i}: {e}"))?;
            let arr = JByteArray::from(obj);
            let data = env.convert_byte_array(&arr).map_err(|e| format!("frame {i} read: {e}"))?;
            let m = &meta_vals[i * 5..i * 5 + 5];
            session.add_frame(
                &data,
                FrameMeta { iso: m[0], exposure_ns: m[1], wb: [m[2], m[3], m[4]] },
            )?;
        }
        let fmt = jstr(&mut env, &format)?;
        let fin = session.finish(OutputOptions {
            format: if fmt.trim().is_empty() { "jpeg".into() } else { fmt },
            jpeg_quality: jpeg_quality.clamp(60, 100) as u32,
            chroma_444: true,
            rotate_cw: 0,
        })?;
        Ok(fin.bytes)
    }));
    match res {
        Ok(Ok(bytes)) => bytes_out(&mut env, &bytes),
        Ok(Err(e)) => {
            throw(&mut env, &e);
            std::ptr::null_mut()
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativeProcessRearBurst: {}", panic_msg(e)));
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativeProcessFrontYuv<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    y: JByteArray<'local>,
    u: JByteArray<'local>,
    v: JByteArray<'local>,
    width: jint,
    height: jint,
    y_stride: jint,
    preset_xml: JString<'local>,
    lut_dir: JString<'local>,
    quality: jint,
    rotate_cw: jint,
) -> jbyteArray {
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>, String> {
        let yv = env.convert_byte_array(&y).map_err(|e| format!("y plane: {e}"))?;
        let uv = env.convert_byte_array(&u).map_err(|e| format!("u plane: {e}"))?;
        let vv = env.convert_byte_array(&v).map_err(|e| format!("v plane: {e}"))?;
        let xml = jstr(&mut env, &preset_xml)?;
        let lut = opt_dir(jstr_opt(&mut env, &lut_dir));
        process_front_yuv(
            &yv, &uv, &vv,
            width.max(0) as usize, height.max(0) as usize, y_stride.max(0) as usize,
            &xml, lut.as_deref(), quality.clamp(60, 100) as u32, rotate_cw.max(0) as u32,
        )
    }));
    match res {
        Ok(Ok(bytes)) => bytes_out(&mut env, &bytes),
        Ok(Err(e)) => {
            throw(&mut env, &e);
            std::ptr::null_mut()
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativeProcessFrontYuv: {}", panic_msg(e)));
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativePreviewCreate<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    image: JByteArray<'local>,
    max_dim: jint,
) -> jlong {
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<jlong, String> {
        let data = env.convert_byte_array(&image).map_err(|e| format!("preview image: {e}"))?;
        let session = PreviewSession::create(&data, max_dim.max(64) as usize)?;
        Ok(Box::into_raw(Box::new(session)) as jlong)
    }));
    match res {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => {
            throw(&mut env, &e);
            0
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativePreviewCreate: {}", panic_msg(e)));
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativePreviewGrade<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    preset_xml: JString<'local>,
    lut_dir: JString<'local>,
    quality: jint,
) -> jbyteArray {
    if handle == 0 {
        throw(&mut env, "invalid preview handle");
        return std::ptr::null_mut();
    }
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>, String> {
        let xml = jstr(&mut env, &preset_xml)?;
        let lut = opt_dir(jstr_opt(&mut env, &lut_dir));
        let session = unsafe { &*(handle as *const PreviewSession) };
        session.grade(&xml, lut.as_deref(), quality.clamp(60, 100) as u32)
    }));
    match res {
        Ok(Ok(bytes)) => bytes_out(&mut env, &bytes),
        Ok(Err(e)) => {
            throw(&mut env, &e);
            std::ptr::null_mut()
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativePreviewGrade: {}", panic_msg(e)));
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativePreviewInfo<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) -> jstring {
    if handle == 0 {
        return string_out(&mut env, "");
    }
    let session = unsafe { &*(handle as *const PreviewSession) };
    string_out(&mut env, &session.info())
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativePreviewDestroy<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    if handle != 0 {
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            drop(Box::from_raw(handle as *mut PreviewSession));
        }));
    }
}

#[no_mangle]
pub extern "system" fn Java_com_dwip_vcam_engine_NativeEngine_nativePreviewGradeImage<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    image: JByteArray<'local>,
    preset_xml: JString<'local>,
    lut_dir: JString<'local>,
    max_dim: jint,
    quality: jint,
) -> jbyteArray {
    let res = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>, String> {
        let data = env.convert_byte_array(&image).map_err(|e| format!("preview image: {e}"))?;
        let xml = jstr(&mut env, &preset_xml)?;
        let lut = opt_dir(jstr_opt(&mut env, &lut_dir));
        preview_grade_image(&data, &xml, lut.as_deref(), max_dim.max(64) as usize, quality.clamp(60, 100) as u32)
    }));
    match res {
        Ok(Ok(bytes)) => bytes_out(&mut env, &bytes),
        Ok(Err(e)) => {
            throw(&mut env, &e);
            std::ptr::null_mut()
        }
        Err(e) => {
            throw(&mut env, &format!("native panic in nativePreviewGradeImage: {}", panic_msg(e)));
            std::ptr::null_mut()
        }
    }
}

#[allow(dead_code)]
fn _cfa_helper(s: &str) -> Result<u8, String> {
    cfa_from_str(s)
}
