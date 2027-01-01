# GPU-less Mobile RAW Denoise + Detail (vcam)

**Baseline.** `merge.rs` streams 12.5MP frames into f16 RGB/weight/luma² arenas and computes `sigma_map = sqrt(var_mean + σ_model²)`, with `σ_model² = g·L/FWC + (3g/FWC)²`, `g = ISO·t/(100·10ms)`, `FWC=6000e⁻`. `vcam_kernels.c` then applies a separable 1D Cauchy bilateral (`1/(1+t²)²`, range `k·sigma`) to Y, then Cb/Cr guided by denoised Y; `color.rs` adds fixed coring `0.006`, `tanh` cap `0.085`, and a wide Gaussian clarity. Gaps: no Poisson–Gamma variance stabilization, no per-frame pairwise Wiener rejection, separable bilateral gradient reversal → watercolor/smudge on flat high-ISO texture, chroma smoothing too weak vs luma, coring/clarity not tied to `sigma_map`, no false-color control after the bilinear demosaic in `vcam_demosaic_accumulate_tile`.

## Equations

1. **Poisson–Gamma / GAT** [2][6]: in normalized radiance, `y = α·P(u/α) + N(0, (3α)²)`, `α = g/FWC`, so `Var(y) = αu + 9α²` (matches `noise_model_std`). With `z = y/α`, `σ=3`, `f(z)=2√(z + 3/8 + σ²)` yields unit-variance Gaussian noise; denoise with `σ_G=1` and invert by the exact unbiased inverse `I_σ(D)` (LUT/closed form), then `û = α·I_σ(D)`.
2. **HDR+ pairwise Wiener** [1][3] (per channel/tile, reference `T₀` vs aligned `T_z`, `D_z = T₀−T_z`, `ρ = RMS(T₀)`, `σ² = λ_sρ + λ_r`): `A_z(ω) = |D_z(ω)|²/(|D_z(ω)|² + cσ²)`, `c = kτ`; `T̃₀(ω) = (1/N)Σ_z[(1−A_z)T_z(ω) + A_zT₀(ω)]`. Spatial stage: `T̂₀(ω) = |T̃₀(ω)|²/(|T̃₀(ω)|² + f(ω)σ²/N)·T̃₀(ω)`, `f(ω)∝|ω|` (typical `s≈0.1`). NEON substitute: replace `|D_z(ω)|²` with local mean `D_z²` over 5×5/8×8 tiles via integral images, avoiding FFT.
3. **Guided filter** [4]: `a_k = (⟨I·p⟩−μ_k p̄)/(σ_I²+ε)`, `b_k = p̄−a_kμ_k`, `q = ā I + b̄`; O(N) via box blurs, `∇q ≈ ā∇I` prevents bilateral gradient reversal. Use denoised `Y` as `I` for both chroma planes; set `ε` from residual `σ²`.
4. **Chromatic / false-color**: joint guided or sparse-tap nonlinear YUV kernel (HDR+ uses two passes) [1]; additionally clamp isolated chroma spikes where `|C−median₃(C)| > 2.5σ_C` and attenuate saturation below `SNR≈3` using color-ratio (`R/G, B/G`) consistency [7].
5. **Adaptive detail**: coring threshold `T = κ·σ_Y, κ≈2.5`; `d = sign(Y−G_σ(Y))·max(|Y−G_σ(Y)|−T,0)`; `boost = L·tanh(a·d/L)` with overshoot clamped to local `min/max ± 0.02` and clarity base from a guided (WLS-like) filter, not plain Gaussian — limits Cornsweet/countershading halos [5].

## Schedules

ISO schedule (anchor 10 ms; `σ_dark = 3g/FWC`; ε in stabilized unit-variance domain; `a` = unsharp amount):

| ISO | g | σ_dark | τ | ε_Y / ε_C | r_Y / r_C (px) | chroma | coring κ | a | clarity |
|---|---|---|---|---|---|---|---|---|---|
| 100 | 1 | 0.0005 | 2 | 0.05/0.10 | 1/3 | 0.15 | 2.0 | 0.35 | 0.10 |
| 400 | 4 | 0.0020 | 4 | 0.08/0.14 | 2/4 | 0.30 | 2.5 | 0.30 | 0.10 |
| 1600 | 16 | 0.0080 | 8 | 0.14/0.22 | 3/5 | 0.55 | 3.0 | 0.22 | 0.08 |
| 6400 | 64 | 0.0320 | 16 | 0.25/0.35 | 4/7 | 0.80 | 3.5 | 0.12 | 0.05 |
| 19200 | 192 | 0.0960 | 32 | 0.45/0.60 | 5/9 | 1.00 | 4.0 | 0.06 | 0.03 |

Frame-count schedule (effective σ ∝ 1/√N; β = residual spatial-shrink mix after temporal merge): **N=1**: temporal off, β=0.50, detail ×0.5; **N=2**: τ×0.7, β=0.35, detail ×0.7; **N=4**: τ×1.0, β=0.20, detail ×0.9; **N=8**: τ×1.3, β=0.10, detail ×1.0; **N=15**: τ×1.6, β=0.05, detail ×1.1; **N=30**: τ×2.0, β=0, detail ×1.15. Ghost guard: `A_z→1` on mismatch (eq. 2 keeps `T₀`); hard-clip `A_z=1` when `|D|² > 9cσ²` and AND with the existing `wm` deghost mask so moving objects never average in.

## Implementation plan (12.5MP, 8-core ARM NEON)

Costs are rough NEON/8-core estimates to confirm against the existing `Timings` counters; 12.5MP = 12.44M px, one f32 plane = 50 MB.

**P0 (~40–55 ms finish; current 6-pass bilateral ≈ 625M taps, est. 80–180 ms):** (i) analytic `α,σ` from ISO/gain, GAT + guided-filter luma/chroma in `finish()`; (ii) σ-linked coring, overshoot clamp, guided clarity base; (iii) false-color chroma-spike clamp. Uses existing `vcam_box_blur_h/v` + NEON.

**P1 (+20–35 ms/frame merge ⇒ ~0.6–1.0 s at N=30; +10–15 ms finish):** streaming pairwise Wiener difference variance against anchor (integral-image 8×8 tiles, deghost-aware `A_z`), plus two-pass joint YUV chroma denoise and ratio-based false-color suppression.

**P2 (optional quality modes):** search-free 4×4 Walsh–Hadamard local shrinkage of luma after GAT (GALOSH [6], ~20–40 ms, INT16-friendly) for N=1 and residual; quarter-res NLM/BM3L-lite guidance (~150–300 ms); pyramid/WLS template unsharp [1][5]. Avoid full BM3D/NLM at 12.5MP CPU (seconds).

**Validate:** extend the `merge.rs` synth tests with Poisson+read noise at ISO 100/1600/19200 and N=1/4/16; assert flat-patch variance reduction ≈1/N and edge overshoot <2%; add golden crops (skin, foliage, text, night sky) checked for watercolor/halo/false color; tune τ/ε on real DNG bursts. Keep 256 tiles, reuse two scratch planes (~100 MB), process Cb/Cr sequentially.

## Sources
[1] Hasinoff et al., HDR+ (SIGGRAPH Asia 2016): https://people.csail.mit.edu/hasinoff/pubs/HasinoffEtAl16-hdrplus.pdf
[3] Monod/Delon/Veit, HDR+ analysis (IPOL 2021): https://arxiv.org/html/2110.09354v1
[2] Mäkitalo & Foi, GAT inverse: https://webpages.tuni.fi/foi/papers/OptGenAnscombeInverse-doublecolumn-preprint.pdf
[4] He/Sun/Tang, Guided Filter: https://people.csail.mit.edu/kaiming/publications/eccv10guidedfilter.pdf
[5] Trentacoste et al., Unsharp/Countershading/Halos: https://www.cl.cam.ac.uk/~rkm38/pdfs/trentacoste12countershading.pdf
[6] Sato, GALOSH (2026): https://arxiv.org/abs/2607.03768
[7] RawTherapee demosaicing/false color: https://rawpedia.pixls.us/demosaicing/ ; darktable raw denoise: https://docs.darktable.org/usermanual/5.6/en/module-reference/processing-modules/raw-denoise/
