# Device profile — vivo Y29 5G (V2420)

## Identity

- **Model**: vivo Y29 5G
- **Model number**: V2420
- **SoC**: MediaTek Dimensity 6300 (`mt6835`), 8 cores, Mali-G57 MC2
- **OS**: Android 16 (API 36)
- **Display**: 720 × 1608 (portrait), ~6.56", 90 Hz class
- **App ABI**: arm64-v8a only; minSdk 29, targetSdk 36

## Cameras

| | Rear (camera 0) | Front (camera 1) |
|---|---|---|
| Facing | back | front |
| Sensor | Sony IMX882, 50 MP Quad Bayer | (vendor front module) |
| Public RAW (Camera2) | **RAW10, 4096×3072 (12.5 MP), RGGB** | **none** |
| YUV output | YUV_420_888 | YUV_420_888, 3264×2448 |
| Aperture | f/1.8 | f/2.0 |
| Focal length | 4.045 mm | — |
| Hardware level | FULL | (backward-compatible) |
| OIS | **none** | none |
| Flash | available | — |

## Rear sensor characteristics (from `dumpsys camera` / CameraCharacteristics)

- Active array size: **4096 × 3072** (RGGB RAW10)
- Black level: **64** (white level **1023**) — 10-bit sensor range
- Sensitivity range: **ISO 100 – 19200**
- Exposure time range: **0.1 ms – 16 s**
- Color filter arrangement: RGGB (`SENSOR_INFO_COLOR_FILTER_ARRANGEMENT` → engine CFA index 0)
- Capabilities: `BACKWARD_COMPATIBLE`, `RAW` (RAW_SENSOR output), `MANUAL_SENSOR`,
  `BURST_CAPTURE` (RAW_BURST_CAPTURE), ZSL
- Max digital zoom: (device-reported; app clamps to 4×)
- Sensor physical size: ~ (reported by device; app reads `SENSOR_INFO_PHYSICAL_SIZE`)

## Vendor tags observed (not consumed by vcam)

- `com.vivo.sensorModeSizeList` contains **8192 × 6144** (50 MP remosaic mode)
- `com.vivo.RemosaicType = 2`
- `com.mediatek` tags: remosaic, hdr, mfnr, zsl (vendor multi-frame/HDR modes)

These are **stock-camera-only** vendor modes. They are not reachable through the public Camera2
API (`ImageFormat.RAW_SENSOR` tops out at 4096×3072 on this device), and vcam does not attempt to
use them.

## Implications for the app

1. **No 50 MP output.** vcam works on the public 12.5 MP grid and recovers detail via multi-frame
   fusion + handheld super-resolution zoom (up to 4×, 2× output density). Do not promise 50 MP.
2. **No OIS.** Alignment must survive hand tremor: vcam uses a top-4 beam robust-SAD search,
   Lucas-Kanade sub-pixel refinement, and per-pixel deghosting instead of trusting a single frame.
3. **Front camera is YUV-only.** It is routed through `nativeProcessFrontYuv` (single frame, light
   denoise, natural colour, no RAW, no burst, no HDR buffers). Any open/configure/device error
   falls back to the rear camera (`onFrontFallback`).
4. **RAW path can fail.** `Camera2Controller` falls back from RAW to YUV_420_888 if RAW cannot be
   configured or stalls (`useRawForRear = false`, `fallbackRawToYuv`). The native engine handles
   both paths.
5. **Memory.** 12.5 MP bursts use ~10 bytes/pixel arenas (~37 MB) plus one RAW frame and a green
   reference plane; app sets `largeHeap=true`.
6. **Exposure/ISO ranges.** App clamps manual ISO to 100..19200 and exposure to 0.1 ms..16 s
   (from probed ranges), with AE compensation steps from the device.
7. **Camera selection.** `findCameraId` prefers backward-compatible cameras with RAW capability
   and large active arrays; camera `0` is preferred for the rear. Depth/helper sensors (tiny arrays,
   <500 kpix or <4 Mpix without backward compat) are ignored.
8. **Burst batching.** Captures are submitted in batches of 4 (`BATCH = 4`) via `captureBurst`;
   up to 30 frames per capture (`CapturePlan.frames` clamped 1..30).