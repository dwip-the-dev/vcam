# vcam preset XML schema (`<vcam_preset version="1">`)

This document describes the strict, versioned preset schema parsed by the Rust engine
(`engine/src/xml_preset.rs`) and mirrored by the Kotlin UI (`app/.../data/Preset.kt`).
The engine is the source of truth: it re-clamps every value on load and always emits
canonical XML. Unknown elements are ignored (with a warning); missing elements fall back
to defaults.

## Document skeleton

```xml
<?xml version="1.0" encoding="UTF-8"?>
<vcam_preset version="1" id="…" name="…">
  <capture …/>
  <denoise …/>
  <tone …/>
  <white_balance …/>
  <color vibrance="…" saturation="…">
    <ccm …/>
    <hsl …/>
  </color>
  <tone_curve>
    <point x="…" y="…"/>
    …
  </tone_curve>
  <effects …/>
  <detail …/>
  <lut …/>
  <output …/>
</vcam_preset>
```

- Root element **must** be `vcam_preset` with `version="1"` (other versions are rejected).
- `id`, `name`: strings (defaults: `id="custom"`, `name="Custom"` on parse; defaults preset uses
  `natural_clean` / `Natural Clean`).
- All numeric attributes are parsed as `f32`/`i64`; non-finite or unparseable values fall back to
  defaults. Booleans accept `true/false/1/0/yes/no/on/off`.

## `<capture>`

Camera capture planning parameters.

| Attribute | Type | Range / allowed | Default |
|---|---|---|---|
| `mode` | string | any (convention: `natural`, `day`) | `natural` |
| `burst_frames` | int | 1..30 (clamped) | 5 |
| `max_detail_frames` | int | 1..30 (clamped) | 15 |
| `zsl` | bool | — | true |
| `awb` | bool | — | true |
| `jw` | bool | enables CCM in engine (`capture.jw`) | true |
| `exposure_bias_ev` | float | -3.0..3.0 | 0.0 |
| `raw` | string | `auto` or `off` (other → `auto`) | `auto` |
| `front` | string | `natural` or `preset` (other → `natural`) | `natural` |

## `<denoise>`

ISO-aware temporal + split luma/chroma denoise.

| Attribute | Type | Range | Default |
|---|---|---|---|
| `luma` | float | 0.0..1.0 | 0.35 |
| `chroma` | float | 0.0..1.0 | 0.55 |
| `iso_ramp_start` | float | 100.0..12800.0 | 1600.0 |
| `iso_ramp_end` | float | `iso_ramp_start+100`..25600.0 | 9600.0 |
| `temporal` | float | 0.0..1.0 | 0.7 |
| `deghost` | float | 0.2..3.0 | 1.0 |

`temporal` is stored but the merge weight is driven by `deghost` and the noise model; `temporal`
is retained for schema/UI parity.

## `<tone>`

Tonal adjustments applied in linear space before the shoulder map.

| Attribute | Type | Range | Default |
|---|---|---|---|
| `exposure_ev` | float | -3.0..3.0 | 0.0 |
| `contrast` | float | -1.0..1.0 | 0.0 |
| `highlights` | float | -1.0..1.0 | 0.0 |
| `shadows` | float | -1.0..1.0 | 0.0 |
| `blacks` | float | -1.0..1.0 | 0.0 |
| `whites` | float | -1.0..1.0 | 0.0 |
| `shoulder` | float | 0.60..0.98 | 0.86 |

## `<white_balance>`

| Attribute | Type | Range | Default |
|---|---|---|---|
| `temperature` | float | -1.0..1.0 | 0.0 |
| `tint` | float | -1.0..1.0 | 0.0 |

Applied as `wr = 1 + 0.24*temp + 0.06*tint`, `wg = 1 - 0.10*tint`, `wb = 1 - 0.24*temp + 0.06*tint`,
folded into the CCM stage.

## `<color>`

Container for vibrance/saturation plus `<ccm>` and `<hsl>`.

| Attribute | Type | Range | Default |
|---|---|---|---|
| `vibrance` | float | -1.0..1.0 | 0.0 |
| `saturation` | float | -1.0..1.0 | 0.0 |

### `<ccm>`

3×3 colour-correction matrix (row-major: `r00 r01 r02 / r10 r11 r12 / r20 r21 r22`).

| Attribute | Type | Range | Default |
|---|---|---|---|
| `r00`..`r22` | float | -2.0..2.0 each | identity (1 on diagonal, 0 elsewhere) |

Only applied when `capture.jw == true`; otherwise identity is forced.

### `<hsl>`

Eight hue bands, each with hue/sat/lum deltas. Attribute names are `{band}_hue`, `{band}_sat`,
`{band}_lum` for bands: `red, orange, yellow, green, aqua, blue, purple, magenta`.

| Attribute | Type | Range | Default |
|---|---|---|---|
| `{band}_hue` | float | -1.0..1.0 (×26°) | 0.0 |
| `{band}_sat` | float | -1.0..1.0 (multiplier) | 0.0 |
| `{band}_lum` | float | -1.0..1.0 (×0.16) | 0.0 |

Band centres / widths (degrees) are fixed in the engine:

| Band | Centre | Inner half-width | Falloff width |
|---|---|---|---|
| red | 0 | 20 | 26 |
| orange | 32 | 14 | 24 |
| yellow | 60 | 14 | 24 |
| green | 120 | 32 | 30 |
| aqua | 180 | 26 | 24 |
| blue | 240 | 30 | 26 |
| purple | 285 | 20 | 24 |
| magenta | 325 | 18 | 24 |

## `<tone_curve>`

Monotone cubic Hermite (PCHIP) curve. Contains 2..16 `<point x="…" y="…"/>` children.
Points are sorted by x and de-duplicated on parse; fewer than 2 points resets to the default
identity curve; more than 16 are truncated.

| Attribute | Type | Range | Notes |
|---|---|---|---|
| `x` | float | 0.0..1.0 | input |
| `y` | float | 0.0..1.0 | output |

Default curve: `(0,0),(0.25,0.25),(0.5,0.5),(0.75,0.75),(1,1)`.

## `<effects>`

| Attribute | Type | Range | Default |
|---|---|---|---|
| `halation` | float | 0.0..1.0 | 0.0 |
| `halation_threshold` | float | 0.0..1.0 | 0.85 |
| `halation_radius` | float | 2.0..64.0 | 18.0 |

Front path forces `halation = 0`.

## `<detail>`

| Attribute | Type | Range | Default |
|---|---|---|---|
| `sharpen` | float | 0.0..1.0 | 0.4 |
| `radius` | float | 0.5..3.0 | 1.2 |
| `clarity` | float | 0.0..1.0 | 0.0 |

Front path caps `sharpen = min(sharpen*0.75, 0.5)`.

## `<lut>`

3D `.cube` LUT reference.

| Attribute | Type | Range / allowed | Default |
|---|---|---|---|
| `file` | string | filename or path, or `none`/empty | `none` |
| `strength` | float | 0.0..1.0 | 0.0 |

Resolved relative to the LUT directory passed to the engine (app: `filesDir/luts/`). Missing/invalid
files are non-fatal (skipped with a log warning). LUT size must be 2..129 with exactly `size³` entries;
tetrahedral interpolation.

## `<output>`

| Attribute | Type | Allowed | Default |
|---|---|---|---|
| `format` | string | `jpeg`/`jpg`, `png16`/`png`, `dng` | `jpeg` |
| `jpeg_quality` | int | 60..100 | 97 |
| `chroma_444` | bool | — | true |

## LMC port notes

LMC (GCam mod) XML files are Android `SharedPreferences` dumps (~2000 keys, many opaque libpatcher
blobs). `scripts/lmc_to_vcam.py` decodes the human-readable keys, maps colour-science intent onto
this schema, and emits a traceability report. Mapping highlights:

- `pref_frames_hdr_key`/`pref_frames_ns_key` → `capture.burst_frames`
- `pref_qjpg_key` → `output.jpeg_quality`
- `pref_awb_key` → capture.awb (always true in vcam)
- `pref_color_transform_key` → curated CCM (Pixel-like punchy transform for profile
  `iphone14_ultra_pixel`)
- `pref_satCCT_*` → CCM diagonal / vibrance / saturation
- `pref_iso_noise_coeff_key` → denoise luma/chroma
- `lib_curve_*` → tone contrast/blacks + tone curve
- opaque `lib_*` blobs have no equivalent; their intent is re-created by vcam's own pipeline.

The bundled `presets/iphone14_ultra_pixel.xml` is produced this way (profile
`iphone14_ultra_pixel`, 15 burst frames, JPEG quality 100). Importing an LMC XML in-app is
detected (`<map>` + `pref_`) and the user is directed to run the converter.