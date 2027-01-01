# iPhone Fusion processing — findings for the vcam RAW engine

**[C]** = Apple primary source / direct briefing; **[S]** = inference, patent, or synthesis (unconfirmed shipping behavior).

## 1. Confirmed facts

- **9-frame Deep Fusion stack [C]** (iPhone 11, iOS 13.2, 2019): rolling buffer supplies 4 short + 4 standard frames pre-shutter; 1 long at press. Three standard + long form a "synthetic long"; the sharpest short then fuses with it (one input is already a 4-frame mean) [1][2].
- **Detail bands [C]:** the Neural Engine fuses pixel-by-pixel in four frequency steps (sky/walls low; skin/hair/fabric high), taking detail from the sharp short and tone/color/luma from the synthetic long; source frames get different noise processing [1][3].
- **Photonic Engine [C]** (iPhone 14, 2022) = Deep Fusion applied "much earlier… on uncompressed images" [4][5]. Apple never says pre-demosaic; "uncompressed" likely means higher bit depth [6], and "more frames merged" is press inference [12].
- **Demosaic timing [S]:** patent US11841926B2 covers fusing demosaiced RGB/YCC pyramids **or** raw Bayer then demosaicing [14] — the IP exists, not proof of shipping use.
- **Smart HDR 4 [C]** (iPhone 13): up to four people each get independent contrast/lighting/skin-tone tuning [7][8]. Frame/EV counts are unpublished; "12 frames, −2.7/+2.3 EV" is unverified SEO content.
- **Smart HDR 5 [C]** (iPhone 15): brighter highlights, richer midtones, deeper shadows, truer skin, layered over Photonic/Deep Fusion [9][15]; internals undisclosed.
- **Semantic masks [C]:** the ANE HyperDETR model segments sky/person/hair/skin/teeth/glasses (384×512, ~17 MB); sky/skin masks guide region-specific denoise/sharpen; person masks drive Smart HDR 4 and Styles [7].
- **"Fusion camera" [C]:** iPhone 16's 48 MP Fusion is hardware branding; software still uses Deep Fusion + zero shutter lag; new Styles read skin undertones [10].
- **Measured trade-offs [C]:** DxOMark 14 Pro — good texture/noise balance, accurate skin, DSLR-like bokeh, but indoor luminance noise, edge ringing, occasional clipped skies [11]; GSMArena: detail "outresolves the sensor," 2× crop ≈ 1× [12].
- **"DSLR-like zoom" [S]:** 48 MP Quad-Bayer + center crop/ML ProRAW [4][13], sharp-short high-freq over averaged tone, semantic micro-contrast, fast-lens-like blur [11] — mostly micro-contrast and clean luminance, not real resolution.

## 2. Likely pipeline (iPhone 14/15/16 stills)

```
rolling ZSL buffer: 4 short + 4 normal pre-shutter; 1 long @ press
 black level / WB -> pyramid alignment + sharpness/confidence
 Photonic Engine: Deep Fusion moved "earlier, on uncompressed images"
   [S: possibly Bayer-domain per US11841926; confirmed only "earlier"]
   +-> synthetic long = mean(3 normal)+long -> tone/color/luma
   +-> sharpest short / hero                -> high-frequency detail
 4-band pixel-weighted fusion (detail=hero, tone=synthetic long)
   semantic masks person/skin/hair/sky (ANE)
 demosaic (if Bayer fusion) -> CCM -> Smart HDR 4/5 local tone map
   per-person exposure/skin; highlight roll-off + desaturation
 masked denoise (stronger sky/skin) + multi-band sharpen/clarity
 Styles (skin-undertone aware on 16) -> HEIF/JPEG/ProRAW
```
Bright scenes → Smart HDR; mid/low → Deep Fusion/Photonic; very dark → Night mode [1].

## 3. Adaptations for our engine

`merge.rs`: streaming weighted mean + sigma map + deghost; `align.rs`: sharpness/confidence; `color.rs`: exponential shoulder, one-scale unsharp, clarity, HSL. Missing: quality weights, detail bands, masks, adaptive coring.

1. **Frame weighting (`merge.rs`).** `hero_sharpness`/`hero_index` are tracked but unused in accumulation. Add scalar `frame_weight` to `vcam_demosaic_accumulate_tile`: `w = confidence·clamp(sharp/hero,.25,1)^0.5·exposure_score`; exposure score = midtone Gaussian × anti-clip penalty (shorts win highlights; longs win shadows via `noise_model_std`); keep the deghost gate.
2. **Two-role fusion.** Keep the robust mean as the synthetic-long tone layer; retain the aligned **hero frame** and add only its high-frequency residual. Build 3 Laplacian bands: take the finest from the hero where local variance/confidence are high and deghost inactive; tanh-limit gain. `OutputPlan` super-res already turns sub-pixel offsets into real detail.
3. **Micro-detail sharpening (`color.rs`).** Replace fixed coring `0.006` with `c = k·σ_map` (k≈1.5–2) so noise is not sharpened; split the unsharp into fine (~1 px) and mid (~2–3 px) bands; keep the 0.085 tanh halo cap. A variance texture mask concentrates gain on fabric/hair/foliage, suppresses flats and caps edge ringing [11].
4. **Skin protection (heuristic first).** Feathered YCC/HSL skin mask (hue 8–35°, mid chroma, luma .25–.85) + sky mask (blue, bright, flat). Skin: −50–70% clarity/sharpen on flat skin, stronger chroma bilateral, hue lock; preserve eye/hair via an edge mask. Sky: stronger luma denoise, zero sharpen, protect gradients. Later: small segmentation model with Apple's mask classes [7].
5. **Tone curve / roll-off (`color.rs`).** Desaturate highlights earlier (~.80 vs .95) with a longer shoulder (knee .72–.8, keep exponential roll-off) to stop clipped skies [11]; add shadow lift from the existing large-radius blur (gain only luma < .35), keep the .46 pivot and black point [9] and ratio-preserving luma scaling.
6. **Capture planner.** Rolling ZSL buffer; request 4 short/4 normal/1 long when motion/light allow; the bracket path handles mixed gains — anti-clip priority for shorts, tag the sharpest short as detail hero. Counts are a starting preset, not an optimum for our sensor.

**Do not copy:** unverified HDR frame/EV numbers; pre-demosaic RAW fusion as shipping fact (patent only); "Fusion camera" as an algorithm.

## Sources

1. https://www.theverge.com/2019/10/1/20893516/apple-deep-fusion-camera-mode-iphone-11-pro-max-ios-13-beta
2. https://petapixel.com/2019/10/28/deep-fusion-demo-trying-out-apples-computational-photography-tech
3. https://appleinsider.com/articles/19/10/02/inside-apples-deep-fusion-the-iphone-11-and-pros-computational-photography-feature
4. https://www.apple.com/newsroom/2022/09/apple-debuts-iphone-14-pro-and-iphone-14-pro-max/
5. https://techcrunch.com/2022/09/07/apple-iphone-14-cameras
6. https://www.techradar.com/features/iphone-14-camera-explained-photonic-engine-quad-pixel-sensors-and-more
7. https://machinelearning.apple.com/research/panoptic-segmentation
8. https://www.apple.com/newsroom/2021/09/apple-introduces-iphone-13-and-iphone-13-mini
9. https://www.apple.com/newsroom/2023/09/apple-unveils-iphone-15-pro-and-iphone-15-pro-max/
10. https://www.apple.com/newsroom/2024/09/apple-introduces-iphone-16-and-iphone-16-plus/
11. https://www.dxomark.com/apple-iphone-14-pro-camera-test-results
12. https://www.gsmarena.com/apple_iphone_14-review-2481p5.php
13. https://www.dpreview.com/articles/apple-s-iphone-15-and-15-pro-imaging-tech-examined
14. https://patents.google.com/patent/US11841926B2/en
15. https://support.apple.com/en-us/111829
