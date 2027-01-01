# Night Sight / Astro / Low-Light Video → vcam parameters

IMX882: 50 MP 1/1.95″ 0.8 µm, 2×2-binned 12.5 MP RAW10, no OIS. D6300: 6 nm, 2×A76+6×A55, Mali-G57 MC2, ~4 TOPS. **[C]** Google primary source; **[S]** our extrapolation.

## 1. Capture schedule (ISO / shutter / frames)

**[C]** Night Sight targets 0.3–3 lux; AF fails <0.3 lux [1]. ZSL viewfinder cap 66 ms; post-shutter capture: handheld ≤333 ms/frame, tripod ≤1 s; 6 frames stabilized, up to 15 handheld; ≤6 s total (15×333 ms=5.0 s; 6×1 s=6 s) [1,2]. HDR+ schedule: gain min while t→8 ms; hold 8 ms, gain→4×; then t and gain rise log-proportionally to 100 ms / 96×; analog gain first [4]. Bracketed Night Sight = 12 short + 3 long, short frame as reference [5].

Adapted no-OIS schedule **[S]** (H=t·ISO; keep clipped fraction <0.5–1%):

| lux | t/frame | ISO | N |
|---|---|---|---|
| >100 | 2–8 ms | 100 | 2–4 |
| 30–100 | 8–16 ms | 100–400 | 4–6 |
| 3–30 | 16–66 ms | 400–1600 | 6–8 |
| 0.5–3 hand | 66–120 ms | 1600–6400 | 8–12 |
| <0.5 hand | 120–200 ms | 6400–12800 | 10–15 |
| gyro-stable | 0.3–1.0 s | 800–3200 | 6–8 |
| astro | 8–16 s | 800–3200 | 6–15 |

N=clamp(round(6 s/t),4,15). No OIS ⇒ 200 ms handheld cap, not 333. Above ISO 12800 prefer longer t; 19200 only if motion forces short t.

## 2. Noise model, alignment, merge

**[C]** σ²=A·x+B (shot+read), A/B set by gain; per-tile variance at tile RMS; HDR+ shrinkage constant c=8 [4]. Night Sight adds mismatch m=d²/(d²+sσ²), **s=0.5**, a spatial temporal-strength factor (more merge in static tiles), minimum weight across color planes, and extra spatial denoise where temporal merge was suppressed [2]. Alignment: 4-level Gaussian pyramid; tile 16/32/64 px by noise (64 in dark); sharpest frame = reference; mask gradients <2.5σ; 90th-percentile flow per bin; gyro gates stability [2].

For vcam **[S]**: keep `σ=sqrt(l·g/FWC+(r·g/FWC)²)` (FWC 6000 e⁻, read 3 e⁻) but add per-ISO LUT σ²=a_iso·μ+b_iso from dark+flat frames (IMX882 unpublished; binned 1.6 µm ⇒ FWC ~4–6 ke⁻, read ~2–4 e⁻). Set merge/flow threshold 2.5σ (already 2.5 in `merge.rs`). Bilateral: range k 2.2–3.0σ luma / 3.5–5σ chroma; radius 1 px luma ≤ISO3200 else 2; chroma 3–4. Denoise ramp **800–12800** (preset default 1600–9600), max strength to 19200. Alignment: switch SAD tiles to 32/64 px when median luma <0.05 or ISO≥6400; apply noise/gradient mask before SAD; reject frame at inlier <0.25 or RMSE >2.5σ; skip sub-pixel LK if coarse confidence <0.1; retain zero-motion candidate (already).

## 3. Highlights, halation, tone, WB

**[C]** HDR+ deliberately underexposes to protect highlights; long bracket frames only in low-motion HDR [4,5]. Night Sight tone [2]: shadow gain A_s=2.2^(1−clamp((log E_v−L_min)/(L_max−L_min))), L_max=200 lux, L_min=0.1 lux (≤~1.13 stop); up to 20% of extra shadow gain also to highlights ×(1−DR); saturation +≤20% as lux falls; vignetting <5 lux; crush deepest shadows to black with an S-curve. HDR+ dehaze: clamp ≤0.1% pixels to zero, only below 7% of white [4].

vcam **[S]**: street lights — short reference, allow core clip, protect halo ring; optional 2–3 long frames at 4× ratio, cap 100 ms hand / 1 s tripod. Halation gate linear luma >**0.92–0.97** (current default 0.85 too low), radius 0.5–1.2% width (~20–50 px), strength 0.15–0.35, warm (1.0,0.55,0.30). Shoulder knee 0.82–0.90 (default 0.86 OK); black point 0.004–0.01 linear; shadow lift cap 2.2×; clarity ≤0.25 at existing w/220 radius (medium-frequency halos are a documented Google failure [2]). WB: center/face-weighted gray-world + top-decile white patch, R/B gains capped ~1.2–2.2×G, retain 20–30% sodium/amber tint instead of full neutralization (Google uses learned FFCC, infeasible here).

## 4. Astro, sky, video

**[C]** Astro: per-frame ≤**16 s** (star-point limit), ≤15 frames, ≤4 min total; two post-shutter AF frames ≤1 s then infinity; hot/warm pixels found via neighbor + cross-frame outliers, replaced by neighbor mean; CNN sky mask drives sky darkening, sky-only NR and contrast [3]. The 2021 "Night Sight video" was only a Live-Photo-style animation of an astro burst [8]. Real Video Boost (Pixel 8 Pro, 2023) records normal video plus HDR+/Night-Sight data with ML stabilization/deblur, rendered in the **cloud**; on-device preview 1080p30 SDR, boosted up to 4K/10-bit, ≤10 min, 60 fps may drop [6,7]. No official video frame/ISO numbers; third-party "12×1/15 s, ISO≤3200" claims are unverified.

vcam **[S]**: Astro cap 16 s but start 6–8 frames / ≤128 s for D6300 thermals; hot-pixel median pre-merge; sky mask = upper region + dark/low-texture classifier with stronger chroma NR; gyro horizon; two alignment hypotheses — star-centroid shift for sky tiles, zero/horizon shift for ground (Google's split unpublished). Video: process 1080p not 12.5 MP; 2–4-frame temporal IIR; shutter 1/30 s (1/15 s <1 lux); ISO cap 3200, 6400 absolute; same σ-derived weights; bypass fusion if motion >2 px/frame.

## 5. Code touchpoints

`merge.rs`: σ-map thresholds, per-ISO FWC/read LUT, bracket caps, A_s formula. `align.rs`: adaptive tile size + gradient mask. `color.rs`: night curve (black crush, 2.2× shadow cap, S), halation 0.95/~28 px/0.25, WB caps + tint retention, sky-mask hook. Preset: denoise ramp 800/12800.

## Sources

1. [Night Sight blog, Google Research 2018](https://research.google/blog/night-sight-seeing-in-the-dark-on-pixel-phones/)
2. [Liba et al., Handheld Mobile Photography in Very Low Light, TOG 2019 (arXiv:1910.11336)](https://arxiv.org/abs/1910.11336)
3. [Astrophotography with Night Sight, Google 2019](https://research.google/blog/astrophotography-with-night-sight-on-pixel-phones/)
4. [Hasinoff et al., HDR+ Burst Photography, SIGGRAPH 2016](https://hdrplusdata.org/hdrplus.pdf)
5. [HDR+ with Bracketing, Google 2021](https://research.google/blog/hdr-with-bracketing-on-pixel-phones/)
6. [Video Boost tips, Google blog 2024](https://blog.google/products-and-platforms/devices/pixel/how-to-use-video-boost-pixel-8-pro)
7. [Pixel Camera Help: Video Boost](https://support.google.com/pixelcamera/answer/14257322)
8. [PetaPixel: Night Sight video animation, 2021](https://petapixel.com/2021/06/07/google-pixel-devices-get-night-sight-support-for-videos-kind-of/)
9. Hardware: GSMArena IMX882 listings; MediaTek Dimensity 6300 product page.
