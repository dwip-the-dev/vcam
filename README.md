# vcam

**A lean computational-photography camera for the vivo Y29 5G (MediaTek Dimensity 6300).**
Rust + C/NEON engine, Kotlin/Jetpack Compose (Material 3) UI, arm64-v8a only.

vcam is built around one idea: a phone with **no OIS and a 12.5 MP public RAW stream** can still
produce clean, detailed, well-graded photos if you treat a burst as a single measurement problem.
It streams up to 30 RAW frames into fixed-size accumulators, aligns them with a robust coarse-to-fine
search plus Lucas-Kanade sub-pixel refinement, rejects blurry/unusable frames, deghosts per pixel,
and finishes with an ISO-aware denoise and a full colour pipeline — all in a bounded memory budget.

---

## What it is

- **Target device**: vivo Y29 5G (`V2420`), MediaTek Dimensity 6300 (`mt6835`), Android 16.
- **Backend**: `vcam_engine` — a Rust crate (`cdylib` + `rlib`) with C/NEON kernels, compiled for
  `aarch64-linux-android` and loaded via JNI as `libvcam_engine.so`.
- **Frontend**: Kotlin + Compose Material 3, Camera2 API, single-activity app (`com.dwip.vcam`).
- **Preset system**: strict, versioned `<vcam_preset version="1">` XML — parsed by both the engine
  and the Kotlin UI; the engine is the source of truth and always re-clamps.
- **Build**: Gradle/AGP for Android, Cargo for the engine, GitHub Actions-friendly (arm64-v8a only).

## Feature highlights

- **RAW16 streaming burst merge** — up to 30 frames, one RAW frame in memory at a time; fixed-size
  f16 RGB numerator + u16 weights + f16 luma² arenas (~10 bytes/pixel).
- **Robust alignment** — 4-level luma pyramid, top-4 beam robust-SAD search (clip 0.20) propagated
  across scales, then 5-iteration Lucas-Kanade sub-pixel refinement on green luma (f16).
- **Sharp-frame selection** — Laplacian-variance sharpness scoring; frames below 35% of the hero
  sharpness (after ≥2 accepted) are rejected as blurry.
- **Per-pixel deghosting** — robust weight `1/(1+(Δ/tol)⁴)` with ISO/noise-aware tolerance.
- **ISO-aware denoise** — split luma (self-guided bilateral) and chroma (luma-guided bilateral),
  with an ISO ramp (1600 → 9600) that scales radius/strength; temporal weight.
- **HDR exposure fusion** — bracketed bursts (0.25× … 2×) fused in radiance space with mid-tone
  and clipping weights.
- **Handheld super-resolution zoom** — digital zoom up to 4× with 2× output density, fusing
  sub-pixel samples from all aligned frames (no extra memory).
- **Highlight reconstruction** — roll-off desaturation towards luminance above 0.95.
- **Halation** — thresholded, Gaussian-blurred glow added in linear space.
- **Colour science** — exposure/WB/CCM, shoulder tone map, edge-aware sharpening + clarity,
  8-band HSL (red/orange/yellow/green/aqua/blue/purple/magenta), vibrance, saturation,
  PCHIP tone curve, 3D `.cube` LUT (tetrahedral), sRGB OETF.
- **XML preset schema** — strict v1, missing tags get defaults, out-of-range clamped.
- **Preset Studio** — live grading preview session (decode once, grade on every slider change).
- **Safe front path** — crash-proof single-frame YUV_420_888 path (BT.601, light denoise, no RAW).

## Hardware reality check

The vivo Y29 5G exposes a **different camera than its headline spec suggests** through public APIs:

| Item | Public Camera2 (what vcam can use) | Reality |
|---|---|---|
| Rear sensor | Sony IMX882, 50 MP Quad Bayer | — |
| Rear RAW | **12.5 MP, 4096×3072, RAW10 (RGGB)** | 50 MP remosaic is a **stock-camera-only vendor mode** |
| Rear lens | f/1.8, 4.045 mm, FULL hardware level | — |
| OIS | **none** | handheld multi-frame is the only stabilisation |
| Front camera | 3264×2448, f/2.0, **no RAW** | YUV_420_888 only |

Implications (and what vcam does about them):

- 50 MP remosaic (`com.vivo.sensorModeSizeList` contains `8192×6144`, `com.vivo.RemosaicType=2`,
  plus `com.mediatek` remosaic/hdr/mfnr/zsl tags) is **not reachable** through Camera2 — vcam
  never promises 50 MP output. It works at the public 12.5 MP grid and uses multi-frame fusion
  for detail instead.
- No OIS means alignment must be robust to hand tremor; hence the top-4 beam search and
  per-pixel deghosting rather than a single reference frame.
- The front camera has no RAW and no burst path: vcam routes it through the crash-proof
  `nativeProcessFrontYuv` path (single frame, light processing, natural colour).
- Vendor HDR/MFNR/ZSL tags are not consumed; vcam implements its own fusion.

## Repository layout

```
vcam/
├── app/                      # Android app (Kotlin + Compose Material 3)
│   ├── build.gradle.kts
│   └── src/main/java/com/dwip/vcam/
│       ├── camera/           # Camera2Controller, models
│       ├── data/             # Preset, XmlPresetRepository
│       ├── engine/           # NativeEngine (JNI bridge)
│       └── ui/              # CameraScreen, PresetStudio, Diagnostics, …
├── engine/                   # Rust + C/NEON engine
│   ├── Cargo.toml
│   ├── build.rs             # compiles c_kernels/vcam_kernels.c
│   └── src/
│       ├── lib.rs, ffi.rs, timing.rs, par.rs, f16.rs
│       ├── align.rs, merge.rs, color.rs, front.rs, preview.rs
│       ├── imageio.rs, linear.rs, xml_preset.rs
│       ├── bin/vcam_cli.rs
│       ├── c_kernels/       # vcam_kernels.c / .h
│       └── jni_api.rs       # com.dwip.vcam.engine.NativeEngine entrypoints
├── presets/                  # shipped vcam_preset v1 XML + luts/*.cube
│   └── lmc_ports/           # LMC port notes
├── scripts/
│   └── lmc_to_vcam.py       # LMC XML → vcam preset converter
├── .github/workflows/       # (empty in this tree; CI intended here)
├── build.gradle.kts, settings.gradle.kts, gradle.properties
└── image.png
```

## Engine build & CLI usage

```sh
cd engine
cargo test                      # run the engine test suite
cargo build --release --bin vcam_cli
```

The CLI exercises the exact same Rust+C pipeline as Android:

```sh
# version
./target/release/vcam_cli version

# validate + canonicalise a preset
./target/release/vcam_cli validate --preset ../presets/day_4995.xml --out /tmp/canonical.xml

# grade a still image (Preset Studio path)
./target/release/vcam_cli grade --input photo.jpg --preset ../presets/natural_clean.xml \
  --output graded.jpg --format jpeg --quality 97 --max-dim 1600 --lut-dir ../presets/luts

# merge a RAW burst
./target/release/vcam_cli burst --raw f0.raw,f1.raw,f2.raw,f3.raw \
  --width 4096 --height 3072 --preset ../presets/day_4995.xml --output merged.jpg \
  --cfa rggb --black 64 --white 1023 --zoom 2 --bracket

# process a DNG (CFA or linear)
./target/release/vcam_cli dng --input master.dng --preset ../presets/natural_clean.xml \
  --output out.jpg --format jpeg --quality 97 --lut-dir ../presets/luts

# benchmark grading throughput
./target/release/vcam_cli benchmark --input photo.jpg --preset ../presets/day_4995.xml \
  --iterations 5 --max-dim 1600 --lut-dir ../presets/luts --json
```

Raw frame files are little-endian 16-bit samples (`width*height*2` bytes). Per-frame metadata can be
supplied with repeatable `--frame-meta iso,exposure_ns,wbR,wbG,wbB`; otherwise `--iso`/`--exposure-ns`/
`--wb` apply to all frames.

## Presets

Shipped presets (in `presets/`): `natural_clean`, `day_4995`, `night_147`, `foliage_159`,
`iphone14_ultra_pixel`. LUTs in `presets/luts/` (e.g. `teal_ember.cube`). Presets are plain XML
following `<vcam_preset version="1">` — see `docs/SCHEMA.md`. They are synced into Android assets
at build time (`syncPresetAssets` Gradle task) and seeded into app storage on first run.

## Android build

- AGP 8.13.2, Kotlin 2.3.10, Compose BOM 2026.03.00, minSdk 29, targetSdk/compileSdk 36.
- `abiFilters = ["arm64-v8a"]`; largeHeap enabled.
- The native library `libvcam_engine.so` must be available under
  `app/src/main/jniLibs/arm64-v8a/` (built from `engine/` for `aarch64-linux-android`).

Local build:

```sh
cd /home/dwip/Downloads/project/vcam   # or your checkout
./gradlew assembleDebug
```

CI is intended to run on GitHub Actions (`.github/workflows/` is the hook point; no workflow is
committed in this tree). The Gradle `syncPresetAssets` task copies `presets/*.xml` and `presets/luts/*.cube`
into generated assets before merge.

## ADB test instructions

```sh
# install
adb install -r app/build/outputs/apk/debug/app-debug.apk

# push presets / LUTs to the adb-friendly drop folder
adb push presets/*.xml /sdcard/Android/data/com.dwip.vcam/files/presets/
adb push presets/luts/*.cube /sdcard/Android/data/com.dwip.vcam/files/luts/

# watch engine timings / results / per-frame status
adb logcat -s vcam | grep -E "VCAM_TIMING|VCAM_RESULT|VCAM_FRAME"

# dump last stats (JSON) from the running app
adb shell run-as com.dwip.vcam cat files/...   # or use the in-app Diagnostics screen
```

The engine logs one `VCAM_TIMING` line per stage, `VCAM_FRAME status=… shift=… conf=… sharpness=…`
per accepted/rejected frame, and a final `VCAM_RESULT format=… width=… height=… sharpest_frame=…
bracket=… bytes=…`. These lines are the contract used by automated device tests.

## LMC XML porting

`scripts/lmc_to_vcam.py` converts an LMC (GCam mod) SharedPreferences XML dump into a vcam preset:

```sh
python3 scripts/lmc_to_vcam.py presets/lmc_ports/iphone14_ultra_pixel.lmc.xml \
  --out presets/iphone14_ultra_pixel.xml \
  --id iphone14_ultra_pixel --name "iPhone 14 Ultra Pixel (LMC)" \
  --report presets/lmc_ports/iphone14_ultra_pixel.notes.md \
  --profile iphone14_ultra_pixel
```

LMC files carry ~2000 keys, most of them opaque libpatcher blobs for LMC's private native libs;
the script decodes every key it understands, maps colour-science intent onto the vcam schema, and
writes a traceability report so nothing is silently dropped. The bundled
`iphone14_ultra_pixel` preset is such a port (15-frame HDR, Pixel-style colour transform, iPhone-warm
rendering). Importing an LMC XML in-app is detected and the user is directed to this conversion.

## Memory budget notes

For a 12.5 MP burst (4096×3072) the streaming accumulator arenas are fixed-size and bounded:

- `acc_rgb`: f16 × 3 = 6 bytes/pixel
- `acc_w`: u16 = 2 bytes/pixel
- `acc_l2`: f16 = 2 bytes/pixel
- **Total ≈ 10 bytes/pixel** (~37 MB for 4096×3072), plus one RAW frame (~25 MB) and the f16
  reference green plane (~25 MB). Peak is roughly independent of frame count because frames are
  consumed one at a time. Arenas are released before denoise/colour.

## Roadmap

- Wire up the (currently empty) GitHub Actions workflow for reproducible arm64 builds.
- Consume vendor remosaic/hdr/mfnr/zsl tags where legally reachable (research, not committed).
- Tune front-camera path further (currently conservative caps).
- Expand preset library and LUT collection.
- Automated on-device regression tests driven by `VCAM_TIMING`/`VCAM_RESULT` log lines.