# iPhone Color Science — Research & vcam Parameter Specification

Target look: **latest iPhone (18 Pro) rendering** expressed through the vcam Rust pipeline
(linear merge → WB → CCM → halation → shoulder tone map → sRGB OETF → unsharp+clarity →
per-pixel tonal/color grading → PCHIP tone curve → 8-band HSL → tetrahedral 3D LUT → output),
delivered as preset `iphone14_ultra_pixel` (filename/id retained per project convention).

## 1. Apple's published pipeline (what we are approximating)

- **Deep Fusion** (iPhone 11+, iOS 13.2): burst of 9 frames (4 short + 4 normal + 1 long), Neural
  Engine selects detail/noise per ~24M pixels. "Computational photography mad science."
  [^1][^2]
- **Smart HDR 4**: local tone mapping, semantic region awareness (skin, sky, foliage treated
  separately), less local contrast than prior gens. [^3][^4]
- **Photonic Engine** (iPhone 14+): applies Deep Fusion *earlier, on uncompressed frames*,
  preserving more color/tonal data; ~10-bit → ~12-bit palette. [^5][^6]
- **Photographic Styles** (v1 13–15, v2 16–17, v3 18 Pro/Duo): "intelligently adjust specific
  colors in different parts of your photos" — skin/sky/shadows are graded independently rather
  than a global tint; tone + warmth + (v3) texture/grain. [^7][^8][^9]
- iPhone 18 Pro: new computational imaging pipeline, upgraded Photographic Styles with texture
  & grain, variable aperture, Apple Reference Image. [^10]

[^1]: Apple iPhone 14 Pro press release — https://www.apple.com/gn/newsroom/2022/09/apple-debuts-iphone-14-pro-and-iphone-14-pro-max
[^2]: Camera HiTech, "Apple Deep Fusion and Photonic Engine Explained" — https://camerahitech.com/2026/09/apple-deep-fusion-and-photonic-engine-explained-how-your-iphone-computes-a-photo
[^3]: AppleInsider / S. de With, iPhone XS camera deep dive — https://appleinsider.com/articles/18/10/02/photography-expert-debunks-iphone-xs-beautygate-details-apples-software-driven-camera-system
[^4]: Halide blog, "iPhone XS: why it's a whole new camera" — https://blog.halide.cam/iphone-xs-why-its-a-whole-new-camera-ddf9780d714c
[^5]: Apple iPhone 14 Pro press release (Photonic Engine) — https://www.apple.com/gn/newsroom/2022/09/apple-debuts-iphone-14-pro-and-iphone-14-pro-max
[^6]: iiwii, "Why iPhone Photos Look Over-Processed" — https://iiwii.info/guides/iphone-photos-over-processed
[^7]: Apple Support, "Use Photographic Styles" — https://support.apple.com/guide/iphone/use-photographic-styles-iph629d2cd37/27/ios/27
[^8]: RAWCraft, "iPhone Photographic Styles" — https://rawcraft.app/guides/iphone-photographic-styles
[^9]: noktur, "iPhone Photographic Styles" — https://noktur.app/learn/iphone/photographic-styles
[^10]: Apple iPhone 18 Pro press release — https://www.apple.com/newsroom/2026/09/apple-debuts-iphone-18-pro-and-iphone-18-pro-max

## 2. Observed iPhone look (vs Pixel / "neutral")

Sources: side-by-side analyses [^11][^12][^13][^14] and colorist notes [^15][^16].

- **Skin**: warm but not orange; reds calmed; facial highlights protected (no clipping); slight
  glow. iPhone avoids Pixel's pink/magenta skin push. [^11][^12][^17]
- **Highlights**: golden/warm bias, lifted/airy, soft roll-off (shoulder ~0.84–0.86).
- **Shadows**: lifted (bright shadows), low local contrast → "smooth" look. [^3][^15]
- **Skies**: clean, slightly teal/cyan vs Pixel's deep saturated blue; less saturation in
  deep blue. [^11][^12]
- **Foliage**: yellow-green, less saturated than Pixel's lush green; Pixel adds cyan tint. [^11][^12]
- **Overall**: moderate contrast, vibrance > saturation, warm WB, filmic S-curve, subtle
  halation glow, mild sharpening, restrained clarity.

[^11]: progradelist, "iPhone 16 Pro Max vs Pixel 9 Pro color science" — https://progradelist.com/electronics/iphone-16-pro-max-vs-pixel-9-pro-which-has-the-most-accurate-color-science
[^12]: tradegradetools, "iPhone 16 Pro Max vs Pixel 8 Pro" — https://tradegradetools.com/electronics/iphone-16-pro-max-camera-vs-pixel-8-pro-which-captures-truer-colors
[^13]: alibaba insights, "iPhone 16 Pro vs Pixel 8 Pro" — https://www.alibaba.com/product-insights/iphone-16-pro-vs-pixel-8-pro-which-camera-captures-truer-colors.html
[^14]: Medium, "Pixel vs iPhone consistency" — https://medium.com/@ahmedhassankharall/pixel-vs-iphone-camera-consistency-is-the-real-difference-ef3f6d165357
[^15]: colorist.legen.uk, "How iPhone processes photos" — https://colorist.legen.uk/basics/how-iphone-processes-photos
[^16]: theeditingstudio.co, "Natural skin tones in Lightroom" — https://theeditingstudio.co/blog/best-iphone-settings-natural-skin-tones
[^17]: noktur, "Less processed photos" — https://noktur.app/learn/iphone/less-processed-photos

## 3. Mapping to vcam pipeline stages

| vcam stage | iPhone intent | Recommended value |
|---|---|---|
| Capture | day, 15 burst / 24 detail, ZSL, AWB, JW | burst_frames=15, max_detail_frames=24 |
| Denoise | moderate luma/chroma, temporal | luma 0.33, chroma 0.57, temporal 0.68, deghost 1.1 |
| WB (linear) | warm, slight magenta→green? | temperature 0.08, tint -0.01 |
| CCM | warm punchy, skin-safe | see table below |
| Halation | subtle glow on brights | 0.10 @ thr 0.84, radius 18 |
| Shoulder tone map | airy highlights, filmic roll-off | shoulder 0.85 |
| Tone sliders | lifted shadows, protected highlights | exposure 0.10, contrast 0.22, highlights -0.24, shadows 0.18, blacks -0.05, whites 0.08 |
| Tone curve (PCHIP) | gentle S, lifted toe | (0,0),(0.2,0.18),(0.5,0.525),(0.8,0.85),(1,1) |
| Sharpen/clarity | moderate edge detail, midtone contrast | sharpen 0.58, radius 1.1, clarity 0.20 |
| Vibrance/saturation | vibrance > saturation | vibrance 0.16, saturation 0.03 |
| 8-band HSL | sky teal, foliage yellow-green, skin protection | see table |
| 3D LUT | hue-twist + filmic (strength 0.4) | iphone_magic.cube |
| Output | max quality | jpeg 100, 4:4:4 |

### CCM (row-major, applied in linear scene space before shoulder)
```
[[1.070, -0.040, -0.020],
 [-0.025, 1.095, -0.020],
 [-0.012, -0.040, 1.070]]
```
Warmer red channel, slightly reduced green cross-talk, blue preserved.

### Per-band HSL (hue in ±26° units via engine: dh = hue*26; sat multiplier; lum*0.16)

| Band centre | hue | sat | lum | Intent |
|---|---|---|---|---|
| red 0° | 0.00 | 0.08 | 0.02 | skin warmth, slight brighten |
| orange 32° | -0.01 | 0.14 | 0.07 | golden highlights |
| yellow 60° | -0.02 | 0.07 | 0.03 | calm yellows |
| green 120° | 0.06 | 0.12 | 0.03 | yellow-green foliage, less sat |
| aqua 180° | 0.05 | 0.12 | 0.02 | teal water |
| blue 240° | -0.20 | 0.14 | -0.03 | sky toward teal, desaturated |
| purple 285° | 0.00 | 0.04 | 0.00 | restrained |
| magenta 325° | 0.00 | 0.02 | 0.00 | skin protection (no magenta push) |

## 4. LUT math (iphone_magic.cube, 33³)

Generated by `gen_iphone_magic_lut.py` (stdlib only). The LUT is in display-referred sRGB space and
is blended at strength 0.4 (tasteful, not over-cooked).

For each grid node (r,g,b) in [0,1] (sRGB):

1. Convert to HSV; luminance `Y = 0.2126·Rlin + 0.7152·Glin + 0.0722·Blin`.
2. **Filmic value**: lift shadows (`+0.02·(0.5−V)` if V<0.5), roll highlights (`−0.015·(V−0.5)`).
3. **Sky/teal twist** (H 195–265°): `H -= 8°·w`, `S *= (1−0.12·w)`.
4. **Foliage twist** (H 90–150°): `H += 6°·w`, `S *= (1−0.10·w)`.
5. **Warm highlights** (Y>0.55): rotate warm hues toward gold (~42°), `S *= (1−0.05·t)`.
6. **Skin protection** (H 0–45°): `S = min(S, 0.72)`, `H += 1°`.
7. **Highlight warmth (RGB)**: if Y>0.6, `R += 0.03·t`, `B -= 0.02·t`.
8. **Shadow lift (RGB)**: if Y<0.25, add ~0.01–0.014 to RGB.
9. Convert HSV→RGB, clamp.

The tetrahedral sampler in `color.rs` (`Lut3D::sample`) interpolates. Blending is
`out = lerp(base, lut(base), strength)`.

## 5. Files

- `out/iphone14_ultra_pixel.xml` — validated preset (0 warnings, round-trips through `parse_preset`).
- `out/luts/iphone_magic.cube` — 33³ LUT.
- `out/gen_iphone_magic_lut.py` — stdlib generator.

## 6. Why these values

- Lifted shadows + negative highlights + soft shoulder = iPhone's "bright shadows, protected
  highlights" Smart HDR signature without the over-processed look. [^15][^17]
- Vibrance (0.16) > saturation (0.03) keeps neutrals clean while boosting muted colors,
  matching iPhone's "punch without oversaturation". [^11]
- Blue band hue -0.20 (≈ −5.2°) + sat 0.14 yields the characteristic teal-leaning but
  not over-saturated sky; green band +0.06 (≈ +1.6°) toward yellow-green foliage. [^11][^12]
- Orange band +sat/lum gives warm golden highlights on skin without orange cast (skin
  protection cap 0.72 in LUT). [^16][^17]
- Halation 0.10 @ 0.84 adds the subtle iPhone glow on bright speculars. [^15]
- LUT strength 0.4 keeps the twist tasteful; the XML parameters alone are already close.