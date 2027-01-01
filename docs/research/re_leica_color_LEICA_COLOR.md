# Leica × Xiaomi color science → vcam "Leica-inspired" recipes

Leica Authentic/Vibrant/Monochrome + Xiaomi AI traits mapped to vcam (`color.rs`, `xml_preset.rs`). **[C]** confirmed by source/code; **[S]** inferred (no official curves/CCM published); tune on chart + scenes.

## 1. Colour traits

**Authentic.** Leica's brief: natural colour, well-drawn shadows, *realistic local contrast*, fine detail with **moderate sharpening**, and **reduced vignetting correction** retaining Summicron corner fall-off [2][3]. Leica's mobile head: shipped JPEGs are "vignetted, muted and contrasty", **higher contrast and slightly desaturated vs Vibrant**, from a separate ISP pipeline, not a post filter [1]. GSMArena (13U): less pop, organic detail, **dark moody shadows**, constant vignette [4]. Lensrentals (M10): biggest JPEG differences in **greens/yellows**, warmer WB; observers note crushed blacks vs open shadows/highlight headroom [9]. DXOMARK 14U: Vibrant best on foliage/blue sky but gives **orange skin**; WB neutral, warm/pink low-light casts [5]. 15U: neutral-but-saturated, accurate bright-light skin, occasional warm cast and low-light oversaturation [6]. Notebookcheck ColorChecker: **Vibrant ΔE2000 materially higher than Authentic** [7].

**Vibrant.** "Vivid yet realistic" [2]: more saturation/contrast, brighter shadows, stronger sky/foliage separation [1][4][5].

**Monochrome / filters.** Yellow/green/orange tune tonal separation; red darkens blue sky; orange is the portrait/sky compromise; green lightens foliage [8][14]. Leica LUX Looks vocabulary: *Cine* warm filmic, smooth highlight roll-off, gentle contrast; *Classic* bright/high-contrast/greenish; *Contemporary* bright shadows, faint red tint; *Brass* warm lifted mids; *Silver* cool steel, lifted shadows; *Bleach* desaturated cool blue; **Halation = warm glow around bright sources**; grain + halation are per-Look sliders [8].

**Xiaomi AI scenes.** MIUI detects blue sky, sunset, overcast, snow, night, city, etc. [10]; AI mode adds saturation/contrast/sharpness punch [11]; recent HyperOS adds local tone mapping for sky highlights and foliage texture [12] **[S]**. Users run Authentic with added contrast and −EV [13] **[S]**.

## 2. Engine constraints [C, color.rs]

CCM applies **only with `capture jw="true"`**. WB: R `1+.24T+.06t`, B `1−.24T+.06t`, G `1−.10t` (T>0 warmer). HSL: hue value ×26°, `sat` = fractional band multiplier, `lum` ×.16 to HSL-L; bands R0 O32 Y60 G120 A180 B240 P285 M325. Positive contrast = tanh S-curve about 0.46 (`k=3.2c`). Tone curve is one shared RGB curve — split toning needs the 3D LUT. Halation glow is fixed warm ratio R1/G.55/B.30, threshold on max channel, radius scaled by width/4096. Clarity = midtone-weighted large-radius luma unsharp ×.70; sharpen ×1.35. LUT = tetrahedral 3D `.cube` (red-fastest), blended after HSL. **No vignette/grain stage; LUTs are non-spatial.**

## 3. Recipe A — `leica_authentic` (primary; values [S], mechanics [C])

`jw="true"`. **Tone:** ev −.05, contrast .18, highlights −.22, shadows +.05, blacks −.05, whites +.03, shoulder .85. **WB:** T +.03, tint +.01. **Color:** vibrance .06, saturation −.03.

**CCM** (rows; sums ≈1): `[1.04,-.02,-.02; -.02,1.05,-.03; -.01,-.03,1.05]`.

**HSL** `(h,s,l)`: red `0,+.02,0`; orange `−.02,−.06,+.04` (skin protect); yellow `−.03,−.05,+.01`; green `−.06,−.08,−.03` (deep, slightly yellow, restrained); aqua `+.02,+.05,0`; blue `−.12,+.05,−.05` (deeper cyan-blue); purple/magenta 0.

**Curve:** `(0,0)(.25,.225)(.5,.52)(.75,.79)(1,1)` — mild S, heavy quarter-tones, no black lift. **FX/detail:** halation .05 / thr .87 / rad 18; sharpen .50 / radius 1.1 / clarity .14 (local contrast is the key cue). **LUT:** `leica_authentic.cube`, strength .30.

## 4. Recipe B — `leica_vibrant` (deltas from A) [S]

contrast .10; ev +.03; highlights −.15; shadows +.10; blacks 0; vibrance .20; saturation +.06; T +.02. CCM `[1.07,-.03,-.04; -.03,1.07,-.04; -.02,-.05,1.10]`. HSL: orange `0,+.10,+.05`; yellow `−.02,+.08,+.03`; green `+.06,+.18,+.02`; aqua `+.04,+.16,+.02`; blue `−.20,+.22,−.02`. Curve `(.25,.245)(.5,.51)(.75,.785)`. Clarity .12; halation .03; LUT strength .15. Cap orange sat — DXOMARK skin warning [5].

## 5. Recipe C — `leica_mono` + filters [S weights, C mechanics]

saturation −1.0, vibrance 0, contrast .22, curve `(.25,.21)(.5,.52)(.75,.80)`, clarity .20, halation .06. Emulate filters with a **CCM whose three rows are identical** (then saturation −1 keeps that luma mix): neutral `.213,.715,.072`; yellow `.28,.69,.03`; orange `.38,.60,.02`; red `.55,.45,0`; green `.15,.80,.05`.

## 6. LUT design (`leica_authentic.cube`, 17³) [S]

Operate on post-OETF 0–1 values. Y=Rec709; `sm=1−smoothstep(0,.5,Y)`, `hm=smoothstep(.5,1,Y)`. Add cool shadows `(−.006,+.002,+.010)·sm`, warm highlights `(+.012,+.004,−.008)·hm` (near-neutral split; stronger split = separate `leica_cine.cube`). Per-channel slope 1.05 about .5 + soft shoulder >.8. Gate tint to 30% on skin mask (hue 15–45°, sat>.18). No spatial ops.

## 7. Gaps for a faithful Authentic [C]

1. **Vignette** — its signature [1][3][4], impossible via LUT: add post-grade radial multiply (corners .82–.88, elliptical, feathered, amount .25–.35). 2. **Grain** stage [8]. 3. Dedicated split-tone tags. 4. Scene classifier gating sky/foliage HSL; until then use static HSL above — avoid stronger AI-style boosts reviewers call oversaturation [5][6][11].

## Sources

1. Fast Company / Leica interview: https://www.fastcompany.com/91550680/these-phones-take-photos-really-dont-look-like-came-from-phone
2. Leica AG, 12S launch (2022): https://leica-camera.com/en-int/news/xiaomi-and-leica-camera-present-their-first-jointly-developed-products
3. Leica AG, 13 Ultra (2023): https://leica-camera.com/en-AE/news/xiaomi-13-ultra-co-engineered-leica
4. GSMArena 13 Ultra: https://gsmarena.com/xiaomi_13_ultra-review-2562p6.php
5. DXOMARK 14 Ultra: https://dxomark.com/xiaomi-14-ultra-camera-test
6. DXOMARK 15 Ultra: https://www.dxomark.com/xiaomi-15-ultra-camera-test-retested/
7. Notebookcheck 14 Ultra: https://www.notebookcheck.net/Xiaomi-14-Ultra-review-The-Leica-phone-comes-up-trumps.830640.0.html
8. Leica LUX manual (Looks/Halation/B&W filters): https://manuals.leica-camera.com/lux/b/1147A9F0-56E0-4212-A90D-44D3068FFDFF/Leica-Looks
9. Lensrentals, Leica Look: https://www.lensrentals.com/blog/2022/08/understanding-the-leica-look/
10. XDA, MIUI AI scene list: https://xdaforums.com/t/ai-scene-detection-categories-in-miui-camera-complete-list.3931534
11. GSMArena, Xiaomi AI saturation: https://gsmarena.com/xiaomi_redmi_9-review-2140p5.php
12. TechYorker HyperOS AI (secondary): https://techyorker.com/xiaomi-15-series-receives-ai-enhanced-photo-editing-features-and-more-with-hyperos-2-0-16-0
13. r/Xiaomi 15U workflow (anecdotal): https://www.reddit.com/r/Xiaomi/comments/1kc1qiu/xiaomi_15_ultra_which_scenarios_to_use_leica/
14. Leica B&W colour filters: https://leica-camera.com/en-US/photography/lens-filters/colour-filters
