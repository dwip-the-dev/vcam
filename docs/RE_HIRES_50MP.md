# Remosaic / 50 MP reachability on vivo Y29 5G (V2420) — research report

## 1. Device facts (confirmed from /tmp/opencode/cam.txt)

- Public Camera2 max output: SCALER_STREAM_CONFIGURATION_MAP exposes RAW/YUV/JPEG up to 4096x3072 (12.5 MP). Rear camera 0 is FULL level and advertises RAW, RAW_BURST_CAPTURE, BURST_CAPTURE.
- Available capabilities (device 0): BACKWARD_COMPATIBLE MANUAL_SENSOR MANUAL_POST_PROCESSING READ_SENSOR_SETTINGS RAW BURST_CAPTURE CONSTRAINED_HIGH_SPEED_VIDEO. No ULTRA_HIGH_RESOLUTION_SENSOR capability. SCALER_STREAM_CONFIGURATION_MAP_MAXIMUM_RESOLUTION is therefore expected to be null.
- Vendor characteristics (device 0):
  - com.vivo.sensorModeSizeList = [4096 3072, 4096 3072, 4096 2304, 1920 1080, 1920 1080, 3264 2448, 3840 2160, 3840 2160, 4096 2304, 8192 6144] — an 8192x6144 (50 MP) mode exists inside the HAL.
  - com.vivo.RemosaicType = 2
  - com.vivo.image_sizes lists 8192 6144 first
  - com.vivo.chi.override.SensorSize = [4096 3072] (default binned mode)
  - com.vivo.RAWInfo = [4096 3072, 2 3, 64 85 10 64]
- Vendor request keys actually exposed (from dumpsys available request keys):
  vivo.control.picturesize.value, vivo.preview.sensorMode, vivo.control.remosaic.capability, vivo.control.image_sizes, com.vivo.mtk.ActualSize, com.vivo.chi.override.CameraComposition, com.mediatek.control.capture.inSensorZoom.mode, com.mediatek.control.capture.packedRaw.enable, com.mediatek.control.capture.processRaw.enable, com.mediatek.control.capture.singleYuvNr.mode, etc.
- Vendor request keys defined but NOT advertised in available request keys:
  com.mediatek.control.capture.remosaicenable (0x800b0006), com.mediatek.control.capture.seamless.remosaicenable (0x800b0007). These are MediaTek HAL tags but are not exposed to third-party apps through availableCaptureRequestKeys.
- Stock camera package: com.android.camera (vivo's camera app, version 13.5.20.2, targetSdk 36). camera.disable_zsl_mode = 1.
- No root / no privileged props observed.

## 2. Web research findings

### Confirmed patterns from other devices

1. Standard Android high-res path (ULTRA_HIGH_RESOLUTION_SENSOR + SCALER_STREAM_CONFIGURATION_MAP_MAXIMUM_RESOLUTION + SENSOR_PIXEL_MODE_MAXIMUM_RESOLUTION) is the documented way to get >12 MP from a Quad Bayer sensor. It is absent on this device (no capability, no max-res map).
2. Xiaomi 108 MP case (Redmi Note 10 Pro Max research): a 12000x9000 YUV stream can be obtained by a third-party app, but only with vendor operating modes (0x80f3/0x80f5/0x8007 as SessionConfiguration session type) + a RenderScript/fixed-size consumer usage + vendor keys (xiaomi.remosaic.enabled). Even then RAW comes back empty; only YUV is real, and only when the HAL's own xiaomi.remosaic.detected gate passes. Without root there is no real full-res RAW.
3. OriTweaks (vivo X200 Ultra, Snapdragon): "Full resolution in camera apps" is an LSPosed/libxposed module that hooks Camera2 inside the app process (SENSOR_PIXEL_MODE_MAXIMUM_RESOLUTION, surface classification, crop rescaling) and requires a companion Magisk/KernelSU module camx-fullsize that sets exposeFullSizeForQCFA=TRUE in camxoverridesettings.txt, adds remosaic rules to the sensor-mode selector, and allowlists apps in vendor.camera.aux.packagelist. It is root-only and targets Qualcomm/CamX, not this MediaTek device.
4. MediaTek vendor tags (com.mediatek.control.capture.remosaicenable, seamless.remosaicenable) are known tags in MTK HALs, but documented third-party usage is sparse; they are typically consumed by the OEM camera app with vendor session modes, not by public Camera2 clients.

### Conclusion of research

There is no documented, root-free recipe for a third-party Camera2 app to obtain 8192x6144 (50 MP) output on a vivo/MediaTek device. The exposed vendor keys are undocumented, and the one well-documented comparable case (Xiaomi) required vendor session-mode constants plus a HAL-side gate. The vivo/MediaTek path additionally requires allowlisting / camxoverridesettings-style changes on Qualcomm; on MediaTek the equivalent is vendor HAL configuration that is not user-accessible.

## 3. API facts verified (for the probe design)

- CaptureRequest.Key(String name, Class<T> type) has a public constructor in current AOSP. CameraCharacteristics.Key(String, Class<T>) also has a public constructor in modern Android. Vendor keys can be constructed by name at runtime.
- CameraCharacteristics.getAvailableCaptureRequestKeys() / getAvailableCaptureResultKeys() / getKeys() return the keys the HAL actually exposes; use these to discover vendor keys rather than hardcoding names.
- CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP_MAXIMUM_RESOLUTION is the correct field to check for high-res modes.
- CaptureRequest.SENSOR_PIXEL_MODE with SENSOR_PIXEL_MODE_MAXIMUM_RESOLUTION (value 1) is the documented trigger for max-resolution mode.
- SessionConfiguration(int sessionType, List<OutputConfiguration>, Executor, StateCallback) accepts a vendor session type (as Xiaomi's 0x80f3 etc. demonstrate), but the valid constants for vivo/MediaTek are not documented.

## 4. Experimental design (safe, opt-in, non-destructive)

Implement an optional HiResProbe (debug-only / hidden setting) that does not touch the normal capture path:

### Phase A — Introspection (safe, no capture)
1. Open rear camera 0, get CameraCharacteristics.
2. Log REQUEST_AVAILABLE_CAPABILITIES. Check for ULTRA_HIGH_RESOLUTION_SENSOR.
3. Read SCALER_STREAM_CONFIGURATION_MAP and SCALER_STREAM_CONFIGURATION_MAP_MAXIMUM_RESOLUTION; log max JPEG/YUV/RAW sizes for both.
4. Enumerate getAvailableCaptureRequestKeys() + getKeys(); print every key whose name contains remosaic|sensorMode|SensorSize|picturesize|ActualSize|inSensorZoom|rebuild.
5. Enumerate com.vivo.sensorModeSizeList, com.vivo.RemosaicType, com.vivo.chi.override.SensorSize, com.vivo.image_sizes via constructed CameraCharacteristics.Key (guarded by runCatching).
6. Dump camera-related getprop (already done).

### Phase B — Standard max-resolution attempt (safe)
1. If max-res map non-null and contains 8192x6144 JPEG/YUV, create an ImageReader at that size and try SENSOR_PIXEL_MODE_MAXIMUM_RESOLUTION. Catch all exceptions/timeouts.

### Phase C — Vendor-key injection attempt (moderate risk, isolated session)
1. Build a CaptureRequest.Builder from TEMPLATE_STILL_CAPTURE.
2. Set vendor keys discovered in Phase A, e.g.:
   - vivo.control.picturesize.value -> candidate values: {8192, 6144} or an index into image_sizes (unknown; try both, guarded).
   - vivo.preview.sensorMode -> candidate: index of the 8192x6144 entry in sensorModeSizeList (unknown).
   - com.vivo.chi.override.SensorSize -> {8192, 6144}.
   - com.vivo.sensor.worktype -> try 1, 2.
   - com.mediatek.control.capture.remosaicenable / seamless.remosaicenable -> 1 (even though not advertised, attempt and catch).
   - com.mediatek.control.capture.inSensorZoom.mode -> 0 (default).
   - CaptureRequest.SENSOR_PIXEL_MODE -> SENSOR_PIXEL_MODE_MAXIMUM_RESOLUTION.
3. Create an ImageReader at 8192x6144 (YUV_420_888 and JPEG), with a large buffer count (1) and a watchdog timeout (e.g. 10 s).
4. Create a SessionConfiguration(SESSION_REGULAR, ...) first (safest). If that fails, do not brute-force unknown session-type constants in production; log and stop.
5. Submit one still capture. Validate the returned buffer: dimensions == 8192x6144, non-zero, not all zeros, and (for YUV) reasonable entropy. Record timing (readout time distinguishes real remosaic vs. upscale, per the Xiaomi research).
6. Always close readers/session in finally.

### Phase D — Decision
- If Phase B or C yields a real, non-degenerate 8192x6144 frame on a stock (non-root) device, promote to a documented, gated feature.
- Otherwise, conclude 50 MP is stock-camera/root-only and keep vcam on the public 12.5 MP grid (current design).

### Safety rules
- Debug builds or an explicit experimental toggle only.
- Run on a background handler, never the UI thread.
- runCatching around every camera call; abort on first SecurityException/CameraAccessException.
- Never set undocumented session-type constants automatically (can crash cameraserver); require a developer override.
- Treat any 50 MP result as experimental/unverified; do not expose as a user-facing 50 MP mode.

## 5. Honest bottom line

50 MP is not reachable by a third-party Camera2 app on this phone without root / Xposed / private HAL configuration.

Evidence:
- Public SCALER_STREAM_CONFIGURATION_MAP tops out at 4096x3072; no ULTRA_HIGH_RESOLUTION_SENSOR capability; SCALER_STREAM_CONFIGURATION_MAP_MAXIMUM_RESOLUTION absent.
- 8192x6144 exists only in vendor com.vivo.sensorModeSizeList / com.vivo.image_sizes, i.e. inside the HAL.
- The MediaTek remosaicenable tags are defined but not advertised in availableCaptureRequestKeys, so a normal app cannot even set them through the supported API.
- The closest documented comparable (Xiaomi 108 MP) required vendor session-mode constants plus a HAL-side gate and still produced no RAW; the vivo path additionally has no public documentation or allowlist access.
- OriTweaks' vivo "full resolution" feature is explicitly root + Magisk/KernelSU camx-fullsize and targets Qualcomm/CamX, not this MediaTek device.

Recommendation for vcam: keep the documented stance — work on the public 12.5 MP grid and recover detail via multi-frame fusion + handheld super-resolution zoom. Implement the Phase A introspection + Phase B standard attempt as a developer-only diagnostic; do not promise or ship a 50 MP mode. If a real 50 MP frame is ever obtained in Phase C on a stock device, gate it behind the experimental toggle and validate buffer entropy/readout time before exposing it.
