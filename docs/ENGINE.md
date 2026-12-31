# vcam engine architecture & pipeline

The engine is a Rust crate (`vcam_engine`, `cdylib`+`rlib`) with C/NEON kernels, exposed to Android
via JNI as `com.dwip.vcam.engine.NativeEngine` and to desktop via `vcam_cli`. Source: `engine/src/`.

## Modules

| Module | Responsibility |
|---|---|
| `lib.rs` | crate root, module list, `engine_version()`, `default_preset_xml()` |
| `align.rs` | pyramid build, coarse robust-SAD beam search, Lucas-Kanade sub-pixel refine, sharpness |
| `merge.rs` | `BurstSession`, streaming accumulation, mean/weight, deghost, exposure fusion, finish pipeline |
| `color.rs` | `grade_in_place` colour science, 3D LUT, PCHIP curve, HSL/CCM |
| `xml_preset.rs` | strict v1 XML parse/validate/clamp/serialize |
| `front.rs` | crash-proof single-frame YUV_420_888 path |
| `preview.rs` | `PreviewSession` for Preset Studio live grading |
| `linear.rs` | DNG read (CFA + LinearRaw) / write (LinearRaw master) |
| `imageio.rs` | JPEG 4:4:4, PNG8/16, decode, downscale |
| `f16.rs` | f32↔f16 conversion (Rust side, mirrors C kernel) |
| `ffi.rs` | FFI declarations for C/NEON kernels + `F16Plane` |
| `par.rs` | tiny thread-pool `par_range` (std threads, 1..8) |
| `timing.rs` | `Timings`, `vcam_log`, stats slot, `now_ms` |
| `jni_api.rs` | JNI entrypoints (Android only) |
| `bin/vcam_cli.rs` | desktop test runner |
| `c_kernels/` | `vcam_kernels.c/.h` (NEON on aarch64/armv7) |

## Data flow — rear burst

1. **Capture (Kotlin)** `Camera2Controller.runRawCapture` captures N RAW_SENSOR frames
   (4096×3072 RAW10) in batches of 4 via `captureBurst`, extracts per-frame metadata
   (ISO, exposure, WB gains) from `TotalCaptureResult`.
2. **Session create** `nativeBurstCreate(width,height,cfa,black,white,ccm,presetXml,lutDir,bracket,zoom)`
   allocates fixed-size arenas (`acc_rgb`, `acc_w`, `acc_l2`) on the output grid.
3. **Per frame** `nativeBurstAddFrame(handle, rawBytes, iso, exposureNs, wbR, wbG, wbB)`:
   - unpack RAW16, compute gain, build 4-level pyramid + green plane,
   - first frame becomes anchor (pyramid + reference green stored),
   - subsequent frames: sharpness check (reject if <0.35× hero after ≥2 accepted),
     coarse robust-SAD beam search + LK refinement; reject if unaligned,
   - accumulate via `vcam_demosaic_accumulate_tile` (demosaic + sub-pixel warp + deghost +
     exposure fusion weights) into arenas.
   - Returns status: 1 accepted (reference/accumulated), 2 rejected blurry, 3 rejected unaligned.
4. **Finish** `nativeBurstFinish(handle, format, jpegQuality)`:
   - mean + sigma map (highlight roll-off above 0.95),
   - CCM (if `jw`) RGB→YCC in place,
   - ISO-aware split luma/chroma bilateral denoise (YCC space) → back to RGB,
   - `grade_in_place` colour science (unless DNG),
   - encode JPEG (4:4:4) / PNG16 / linear DNG.
   - Logs `VCAM_RESULT`, stores JSON stats.

## Alignment (`align.rs`)

- **Pyramid**: level 0 is half-resolution (w/2 × h/2) radiance-normalised green average of 2×2
  CFA cells; 4 levels (each half of previous), stopping below 48 px.
- **Sharpness**: Laplacian variance normalised by mean luminance (`lvar/(mean+0.03)`).
- **Coarse search** `estimate_shift_coarse`: top-4 beam. At the coarsest level search radius 8;
  propagation doubles shift and searches ±2 at finer levels. Each candidate scored by
  `vcam_robust_sad_rect_f32` (clipped SAD, clip 0.20) averaged over a central ROI.
  Returns full-resolution pixels (×2). Absurd shifts (>12% of frame) → confidence 0.05.
- **LK refinement** `refine_shift_lk`: 5 iterations of robust Lucas-Kanade on green luma planes
  (f16), stride 2, margin 16; clamps per-step update to ±2 px; confidence from RMSE + inlier ratio.

## Merge / accumulation (`merge.rs`)

- **Output plan** `OutputPlan::for_zoom`: zoom clamped 1..4; output density `s = min(zoom,2)`;
  `out_w = round((w/zoom)*s)` (clamped to sensor, even). For 2× zoom output keeps full 12.5 MP.
- **Gain model** `gain_abs = (exposure_ns*iso)/(10ms*100ISO)`; noise model shot+read (FWC 6000 e⁻,
  read noise 3 e⁻).
- **Frame acceptance**: first frame anchor; blurry if sharpness <0.35× hero after ≥2 accepted;
  unaligned if LK confidence ≤0.05 and coarse ≤0.06 after ≥2 accepted.
- **Demosaic** `demosaic_patch`: Hamilton-Adams edge-directed green + colour-difference chroma,
  2-px border padding for safe bilinear sampling.
- **Per-pixel deghost**: `tol = deghost_k*(0.05+0.35*Lref)+noise_tol`; weight
  `1/(1+(Δ/tol)^4)` where `Δ = L - Lref`.
- **Exposure fusion** (bracket mode): multiply by mid-tone Gaussian `exp(-0.5*((L-0.18)/0.32)²)`
  (floor 0.02) and by 0.02 if any channel exceeds clip level 0.97.
- **Highlight reconstruction**: above 0.95, desaturate towards luminance by up to 65%.
- **Mean/sigma**: `mean = acc_rgb/weight`, `sigma = sqrt(var_mean + noise²)`.

## Denoise (finish stage)

- ISO ramp factor `iso_f = smoothstep(iso_ramp_start, iso_ramp_end, iso)` (cubic Hermite),
  applied to luma radius (1..3) and range (1.5..2.8) and chroma radius (1..4).
- Luma: self-guided bilateral (h then v), radius `luma_radius`, range `luma_range_k*sigma_map`.
- Chroma (planes R-Y, B-Y in YCC): luma-guided bilateral.
- Noise map `sigma_map` passed as guide scale.

## Colour science (`color.rs` `grade_in_place`)

Input is scene-linear planar RGB (anchor-exposure referred). Order:

1. **Exposure/WB/CCM**: `exp_gain = 2^exposure_ev`; WB factors from temperature/tint; CCM (if `jw`)
   folded with WB+exposure; clamped ≥0.
2. **Halation** (linear): thresholded high-lights blurred (Gaussian, radius from `halation_radius`),
   added as glow (R full, G ×0.55, B ×0.30), strength ×0.75.
3. **Shoulder tone map + sRGB OETF**: above `shoulder` knee, `knee + span*(1-exp(-(mx-knee)/span))`;
   per-channel scale; then `linear_to_srgb`.
4. **Sharpen** (edge-aware, on luma): unsharp mask with coring 0.006 and tanh soft-limit 0.085,
   amount `sharpen*1.35`.
5. **Clarity** (local contrast, mid-tone weighted): large-radius Gaussian (6..48 px), amount
   `clarity*0.70`, tanh limit 0.07.
6. **Per-pixel grading** `grade_pixel`:
   - tonal: shadows/highlights/blacks/whites/contrast on luma (ratio-preserving),
   - point tone curve (PCHIP LUT, 1025 entries) per channel if non-identity,
   - HSL 8-band hue/sat/lum deltas + vibrance + saturation,
   - 3D LUT blend by `lut.strength`.
7. **3D LUT** tetrahedral interpolation over `size³` grid, domain min/max.

## Front path (`front.rs`)

- Validates dimensions (16..8192).
- YUV (BT.601 limited range) → sRGB → linear.
- Light YCC denoise (fixed radius 1–2, range from preset denoise clamped 0..1).
- Caps preset: `halation=0`, `sharpen = min(sharpen*0.75, 0.5)`.
- Full `grade_in_place` then JPEG encode.

## Preview (`preview.rs`)

`PreviewSession::create(bytes, maxDim)` decodes and downscales to fit `maxDim`, linearises once.
`grade(presetXml, lutDir, quality)` clones the cached linear image, grades, encodes JPEG.
`preview_grade_image` is the one-shot convenience. Used by Preset Studio.

## JNI surface

Kotlin class: `com.dwip.vcam.engine.NativeEngine` (object). Native lib: `vcam_engine`.

| JNI method | Purpose |
|---|---|
| `nativeVersion` | engine version string |
| `nativeEngineInfo` | JSON: name/version/arch/os/threads/schema_version/features |
| `nativeLastStats` | JSON stats of last finished capture |
| `nativeDefaultPreset` | default preset XML |
| `nativeValidatePreset` | canonical XML or `ERROR: …` |
| `nativeBurstCreate` | create streaming session (returns handle or 0) |
| `nativeBurstAddFrame` | add one RAW frame → status int |
| `nativeBurstFinish` | finish + encode → bytes (consumes handle) |
| `nativeBurstDestroy` | drop session |
| `nativeProcessRearBurst` | one-shot burst (all frames at once) |
| `nativeProcessFrontYuv` | front YUV path → JPEG bytes |
| `nativePreviewCreate/Grade/Info/Destroy` | Preset Studio session |
| `nativePreviewGradeImage` | one-shot preview grade |

All entrypoints are wrapped in `catch_unwind` and throw `RuntimeException` on failure/panic.

## Timings & log format

`Timings` fields: `align_ms, merge_ms, finish_decode_ms, denoise_ms, color_ms, encode_ms,
frames_accepted, frames_rejected`. `engine_total_ms()` sums the six stage times.

Log lines (via `vcam_log` → logcat tag `vcam` on Android, stderr elsewhere):

```
VCAM_TIMING stage=<stage> align_ms=.. merge_ms=.. denoise_ms=.. color_ms=.. encode_ms=.. engine_ms=.. frames_accepted=N frames_rejected=M
```

Per frame:
```
VCAM_FRAME status=<Reference|Accumulated|RejectedBlurry|RejectedUnaligned> shift=(x,y) conf=.. sharpness=.. align_ms=.. merge_ms=..
```

Final:
```
VCAM_RESULT format=<fmt> width=W height=H sharpest_frame=N bracket=<bool> bytes=B
```

Front path logs `VCAM_TIMING stage=front color_ms=.. encode_ms=.. total_ms=..`.
Preview logs `VCAM_TIMING stage=preview total_ms=..`.
CLI burst logs `VCAM_TIMING stage=cli_burst capture_ms=.. align_ms=.. merge_ms=.. denoise_ms=.. color_ms=.. encode_ms=.. engine_ms=.. total_wall_ms=..`.

Stats JSON (stored in process-local slot, readable via `nativeLastStats`) includes format, width,
height, bytes, frames_accepted/rejected, sharpest_frame, bracket_mode, zoom, timings.

## C/NEON kernels (`c_kernels/vcam_kernels.c`)

- `vcam_f32_to_f16` / `vcam_f16_to_f32`
- `vcam_downsample2_f32`
- `vcam_sad_rect_f32` (NEON on arm), `vcam_robust_sad_rect_f32` (clipped)
- `vcam_lk_refine_green` (bilinear f16 sampling, robust weighting)
- `vcam_demosaic_accumulate_tile` (Hamilton-Adams demosaic + warp + weights)
- `vcam_ccm_rgb_to_ycc`, `vcam_ycc_to_rgb`, `vcam_rgb_to_luma`
- `vcam_bilateral_h/v`, `vcam_blur_h/v`

Compiled by `build.rs` with `-O3`; NEON flags on aarch64/arm. Rust side uses `par::par_range`
(std threads) for tile/row parallelism.

## CLI

See `engine/src/bin/vcam_cli.rs`. Subcommands: `version`, `validate`, `grade`, `burst`, `dng`,
`benchmark`. Flags documented in `usage()`; supports `--json` on benchmark. Memory-maps RAW frames
via `memmap2` to avoid a second user-space copy.