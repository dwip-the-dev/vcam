# Xiaomi "insane sharpness" reverse-engineering → Vivo Y29 (12.5MP RAW10, no OIS)

*2027-01-01. **[C]** official/peer-reviewed · **[T]** teardown/measurement · **[S]** inference.*

## 1. What Xiaomi actually does

The DSLR-like look is a **stack**, not one SR model:

1. **Optics + high-pixel crop — biggest real factor at 120 cm.** Flagship zooms use real tele/periscope modules (15 Ultra: 50MP/70mm + 200MP/100mm periscope [12]); mid zoom is a center crop of a high-res readout (15 Pro's 120mm tele uses high-pixel mode to reach 240mm/10x [2]). "Super Pixel" is just 4/9/16-to-1 binning [18]; "High Pixel" remosaics Quad/Nona CFA into Bayer via interpolation, usually in software [4].
2. **RAW multi-frame fusion.** FusionLM 2.0 = "pixel-level multi-frame fusion in RAW" [1]. Xiaomi's SDK says temporal multi-frame NR cuts Poisson noise [3]. Qualcomm MFNR: capture 5–7 frames, pick the sharpest **anchor**, average ~3–4 neighbors; frame differences are noise [4]; aligned averaging gives ~√N SNR (4 frames ≈ 6 dB) [5,17].
3. **Sub-pixel burst SR.** Hand tremor supplies sub-pixel shifts. Google Handheld MFSR aligns tiles and merges CFA samples via **anisotropic-Gaussian kernel regression** onto a denser grid with robust deghost weights, skipping demosaic; ~100 ms/12MP frame; basis of Super Res Zoom/Night Sight [6]. Kernel-aware burst SR estimates the burst PSF before restoring [15].
4. **Learned denoise/SR.** Xiaomi's camera department publishes ELSR, a 6-conv + pixel-shuffle video-SR net (0.09 W/30 fps, Dimensity 9000) [7]; XiaomiMMAI's NTIRE RAW-SR entry trains **denoise → deblur → 2x SR** jointly (DB-HAT, 20.9M params) [8]. A 14 Ultra teardown found MIALGO `SDSR` (UNet ~250 MB), FaceSR, ArcSoft `libarcsoft_raw_sr.so` (~88 MB) + `turbo_fusion_mfnr`, and per-lens Chromatix tuning (5x tele +16%) [9] — **[T]** names only, internals closed.
5. **Generative zoom — the "insane at max zoom" trick.** Xiaomi's AISP account: Ultra Zoom is a distilled **Stable-Diffusion** model (>2M images; LR image as prompt; segmentation + SR; ≤6 steps; seconds/4K). A discriminator separates real from invented texture; outputs carry an AI watermark [11]. At extreme zoom, texture is partly **generated, not resolved**.
6. **Tuning/look.** Chromatix + mi_tuning + Leica looks add multi-scale sharpening, local contrast and tone curves (microcontrast); DXOMARK found controlled ringing but low-light detail loss/ghosting [12]. ProFocus is AF tracking only, not SR [19].
7. **Reality check [T].** On a Redmi Note 10 Pro (HM2 9-cell), dim-light "108MP" was a 12MP frame upscaled 3x + sharpening: noise autocorrelation matched 12MP, readout time unchanged, logs show `VirtualCameraReprocessor 4000x3000→12000x9000`; real remosaic needed ISO ≤100 + bright light. Best measured result: **8-frame burst**, sub-pixel phase-correlation alignment (drift <0.2 px), average, unsharp mask (amount 2.2, radius 1.8): flat noise 0.34 vs 0.84 stock [10].

## 2. Target hardware

Y29: 50MP f/1.8 1/1.95" 0.8 µm Quad-Bayer-class main, Dimensity 6300, no OIS [14]; third-party RAW is the 12.5MP (likely 4-in-1) RAW10 stream (verify sensor ID; full 50MP RAW likely blocked). At 120 cm its max zoom is crop-only. Target: the **look** — clean luminance, crisp edges, microcontrast — not tele resolution.

## 3. Implementable pipeline (Rust orchestration, C/SIMD kernels)

- **Capture:** 6–10 RAW10 frames, AE −0.5 EV, ISO cap ~800–1600, shutter ≤1/100 s (no OIS), ZSL ring + gyro; anchor = max Tenengrad on green.
- **RAW prep:** unpack RAW10→u16; black subtract, lens-shading flat field, WB; RGGB planes; per-ISO Poisson-Gaussian variance σ² = a·signal + b from flat frames.
- **Align:** 2-level pyramid; integer phase correlation on green → sub-pixel Lucas–Kanade/ECC on 64–128 px tiles (open-source LK-R/MFSR reference [16]); gyro init; confidence from residual/texture; reject bad tiles.
- **Merge (core SR):** accumulate per-color samples onto a **2x grid** with 3×3 anisotropic-Gaussian kernel regression [6]; covariance from the structure tensor (narrow on detail, wide on flat); robust Huber/anchor-difference weights for deghost. Cheaper fallback: sub-pixel-shifted weighted average. Gain ≈√N noise plus denser sampling.
- **CFA:** merge color planes, then edge-directed demosaic (RCD/AHD); direct CFA merge avoids demosaic blur [6].
- **Denoise:** RAW-domain wavelet/guided filter, weak luma/strong chroma, strength ∝ σ; optional tiny CNN (ELSR-style [7] or NAFNet-lite via NCNN/Vulkan) trained on this sensor's noise — **[S]**.
- **Sharpen/local contrast (the look):** mild Wiener or 3–5 Richardson–Lucy with measured PSF first; then edge/noise-masked luma unsharp (radius 0.8–1.2 px, amount 0.5–1.0 at 2x); multi-scale clarity at radii ~2/8/32 with small signed amounts; clamp overshoot/halos; never sharpen flat noisy areas.
- **Tone/color:** bilateral base/detail split, lift shadows, filmic S-curve, CCM + modest saturation.
- **Zoom:** crop the 2x merged ROI and compute only that ROI; honest SR to ~2–3x; beyond that upscale + clarity, optionally a diffusion prior explicitly flagged AI [11] — **[S]**, expensive.
- **Validate:** MTF50/dead-leaves, flat-patch noise std, edge overshoot %, ghost score; tripod vs handheld; single vs burst. Targets: noise ↓≈√N, MTF50 ↑, overshoot <~5%.

## 4. Confidence notes

**[C]** FusionLM, MFNR, remosaic, kernel-regression MFSR and diffusion Ultra Zoom are official/peer-reviewed [1–8,11,12]. **[T]** Library names, sizes, vendor tags and remosaic thresholds are single-device reverse engineering [9,10,13] — existence proof, not spec. "XLAIDenoise" has **no verifiable public source** (likely an internal Qualcomm/Xiaomi symbol) **[S]**; exact per-shot path and Y29 sensor ID unverified **[S]**. The look = high-SNR fusion + microcontrast sharpening + tele optics + (extreme zoom) generated texture; the first two transfer to the Y29.

## Sources

1. https://www.mi.com/global/product/xiaomi-15
2. https://www.mi.com/global/discover/article?id=3777
3. https://dev.mi.com/xiaomihyperos/ability/camera
4. https://www.xda-developers.com/qualcomm-camera-isp-snapdragon/
5. https://pmc.ncbi.nlm.nih.gov/articles/PMC8215099
6. https://arxiv.org/abs/1905.03277
7. https://arxiv.org/pdf/2208.14600
8. https://arxiv.org/abs/2404.16223
9. https://github.com/wuchuzuoyou/-14ultra-/blob/main/%E5%B0%8F%E7%B1%B314Ultra_%E6%BE%8E%E6%B9%83OS1_vs_%E6%BE%8E%E6%B9%83OS3_%E6%8B%8D%E7%85%A7%E5%85%A8%E6%B5%81%E7%A8%8B%E5%B7%AE%E5%BC%82%E5%88%86%E6%9E%90%E6%8A%A5%E5%91%8A.md
10. https://raw.githubusercontent.com/AbhiramJayasankar/redmi-note-10-pro-max-108mp-camera/main/docs/RESEARCH.md
11. https://bcguiguzi.github.io/posts/9ccc6cbcaeb1b704c29861517705deb2/
12. https://www.dxomark.com/xiaomi-15-ultra-camera-test/
13. https://mcpro24fps.com/guide/mcpro35mm/devices/xiaomi-poco-redmi-black-shark
14. https://www.gsmarena.com/vivo_y29-13587.php
15. https://arxiv.org/abs/2112.07315
16. https://github.com/matthew777777/RawLens/blob/main/docs/FEATURES.md
17. https://raw.githubusercontent.com/AIISP/isp_handbook/main/part6_consumer_photography/ch04_mobile_isp_chips/ch04_mobile_isp_chips_en.md
18. https://pixelcraft.photo.blog/2023/11/14/smartphone-cameras-pixel-binning-and-the-art-of-megapixel-hype
19. https://mi.com/uk/product/xiaomi-15t-pro/specs
