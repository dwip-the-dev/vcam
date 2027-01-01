# Handheld SR for vcam: Wronski et al. 2019 → GPU-less Rust+C

**[C]** = confirmed in cited sources; **[S]** = speculative engineering adaptation to our 12.5 MP burst / ~1.2 m subject.

## Baseline in our code [C: local code]
`OutputPlan::for_zoom` (engine/src/merge.rs:120) maps zoom=2 to a half-width ROI reconstructed on the full w×h grid. `accumulate_frame` calls `vcam_demosaic_accumulate_tile` (c_kernels/vcam_kernels.c:318), which Hamilton–Adams-demosaics a raw patch, bilinearly samples 4 neighbours at `anchor+shift`, applies a scalar deghost `wm=1/(1+((L−Lref)/tol)^4)`, and adds to shared-weight f16 RGB accumulators. `align.rs` gives one **global** shift (beam SAD on quad-averaged pyramid + one 5-iteration LK on interpolated green). Missing: per-channel CFA sampling, subpixel anisotropic kernels, local flow, noise-corrected robustness.

## Confirmed math [C] (Wronski 2019 §5; IPOL 2023 §2)
**1. Kernel regression, Bayer domain.** Treat R, G, B raw samples from N frames as irregular samples of 3 continuous signals; each sample contributes **only to its own colour channel**:
`Î_c(x) = Σ_n r_n(x) Σ_{(u,v)∈N3_n} w_n(x,u,v) J_{n,c}(u,v) / Σ_n r_n(x) Σ_{N3_n} w_n`,
with `w = exp(−½ dᵀΩ⁻¹d)`, `d = V_n(x) − (u,v)` on the moving frame's grid; gather the 9 nearest same-colour samples per frame; normalize per channel. Online accumulation needs one pass, no demosaic. Equivalent to drizzle / shift-and-add with anisotropic, structure-adaptive footprints ([Fruchter & Hook 2002](https://iopscience.iop.org/article/10.1086/338393)).

**2. Structure tensor Ω from Bayer quad luminance.** Half-res guide `G=¼(R+G₁+G₂+B)`; four averaged corner gradients give `S = Σ_{i=1..4} [gx_i², gx_i gy_i; gx_i gy_i, gy_i²] = Bᵀ diag(λ₁,λ₂) B`. Define anisotropy `A = 1 + √(λ₁−λ₂)/(λ₁+λ₂) ∈[1,2]`, noise/detail `D = clamp(1 − √λ₁/Dtr + Dth, 0, 1)`; kernel stds `k₁ = kdet[(1−D)f₁ + D·kden]`, `k₂ = kdet[(1−D)f₂ + D·kden]`; **Ω = Bᵀ diag(k₁²,k₂²) B**, bilinearly upsampled from half-res. IPOL's corrected `f₁ = kshrink⁻¹(A−1)+(2−A)`, `f₂ = kstretch(A−1)+(2−A)`; tuned `kstretch=4, kshrink=2`, `kdet=0.25–0.33 px`, `kden=3–5`, `Dth=0.71–0.81`, `Dtr=1.0–1.24` (SNR 30→6). Stretching along edges suppresses zippering and misalignment; widening in flat/noisy regions denoises.

**3. Noise-corrected robustness R.** Half-res RGB guide per quad: `G=(R, (G₁+G₂)/2, B)`. On 3×3 windows get `σ_p = ‖std_c‖₂`, `d_p = ‖μ_ref−μ_n‖₂`. Monte-Carlo noise curves `σ_t(μ), d_t(μ)` (Poisson–Gaussian + clipping) yield `σ_c = max(σ_p,c, σ_t,c)`, Wiener shrinkage `d_c = d_p,c³/(d_p,c²+d_t,c²)`, then `d=‖d_c‖₂, σ=‖σ_c‖₂`:
`R = clamp(s·exp(−d²/σ²) − t, 0, 1)`, `t=0.12`, `s=2` if local flow spread `M=√(Mx²+My²)>0.8 px` else `s=12`; final `r = min_{5×5} R`. Aliasing (d≈σ) merges; motion/occlusion (d≫σ) is rejected. Accumulated `Rc=Σ_{n≥2} r_n` drives frame-count-aware fallback: merge reference last with `Ω′=8Ω` on 5×5 when `Rc<8`, or single-frame demosaic when very low.

## Alignment, frames, SR gain [C]
Subpixel accuracy ≈**0.1 px** (3 ICA/LK iterations after multi-scale block matching, patch size T=16/32/64 by SNR; quadratic SAD fitting was insufficient). On quad-averaged images LK error ≈2× worse than on low-pass full-res guides. Two prerequisites: lens aliasing (sampling ratio <2; phones 1.5–1.8) and diverse subpixel offsets (hand tremor; near-linear motion still equidistributes). PSNR grows ~linearly with N: ~8 frames reach 40 dB in good light, low light benefits to ~15–20 frames; useful SR gain ≤2× (little beyond), and too many frames hurt via scene change.

## Practical algorithm for our 12.5 MP burst [S]
Target 2× zoom at ~1.2 m demands **local** flow (parallax + perspective across the subject) and 12–16 short-exposure frames.
1. Linearize each RAW16 with existing black/white/WB/rel_gain; keep floating `G` guide + `S,Ω` at half-res, `R` at full-res per frame.
2. Replace global `refine_shift_lk` with 32–64 px tile-wise 3× ICA on a low-pass full-res green guide (cheap 3×3 binomial low-pass instead of FFT, to de-alias Bayer); bilinear-interpolate the flow field at each output pixel.
3. Add a dedicated Bayer-domain `vcam_sr_accumulate_tile`: for each output pixel and each frame, compute `V_n(x)`, bilinearly fetch Ω and `r`, gather 9 nearest same-colour raw samples within a 5×5 window, accumulate `num_c += w·r·J`, `den_c += w·r` in 6 f32/f16 planes (currently 3 RGB + 1 shared weight; add per-channel weights or 3 extra f16 weight planes).
4. Accumulate reference last with `Ω′=8Ω`, 5×5 gather where `Rc<8`; fall back to existing Hamilton–Adams demosaic for very low `Rc`.
5. Feed normalized per-channel RGB into existing `finish()` with **reduced** bilateral luma denoise (kernel regression already denoised) and mild post-sharpen.

## Ranked implementation steps [S]
1. Per-channel accumulators + Bayer-domain gather kernel with isotropic Ω=I (validates the plumbing on synthetic shifted bursts).
2. Structure tensor Ω from quad luminance + SNR-based tuning (biggest sharpness win, no alignment change).
3. Noise-corrected R with our `noise_model_std` serving as MC curves; 5×5 min.
4. Tile-wise local flow (3 ICA iterations, low-pass green) + motion-spread `s` switch.
5. Frame-count-aware reference fallback and reduced denoise in `finish()`.
6. Tune burst length/frame rejection on real 1.2 m handheld bursts; verify lens aliasing (MTF) before chasing >2×.

## Sources
[C] [Wronski et al. 2019, arXiv:1905.03277](https://arxiv.org/html/1905.03277v2); [IPOL 2023 Lafenetre et al., Implementing Handheld Burst Super-resolution](https://ipol.im/pub/art/2023/460/article_lr.pdf); [Google AI Blog, Super Res Zoom](https://research.google/blog/see-better-and-further-with-super-res-zoom-on-the-pixel-3/); [Fruchter & Hook 2002, Drizzle](https://iopscience.iop.org/article/10.1086/338393); [Bart Wronski, gradients on grids](https://www.bartwronski.com/2021/02/28/computing-gradients-on-grids-forward-central-and-diagonal-differences/).
