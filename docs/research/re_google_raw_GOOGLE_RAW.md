# Google RAW → vcam: implementable techniques

Legend: **[C]** confirmed by Google/primary source; **[P]** proposed/speculative. Anchors: `merge.rs` noise model L215, σ-map L536, bilateral L587, highlight desat L524; `color.rs` WB/CCM L579, shoulder L643, unsharp L672, clarity L716, grade L373.

## 0. Attribution corrections
- **Photonic Engine is Apple's** (iPhone 14, 2022): Deep Fusion applied earlier, on RAW. Google's silicon is **Tensor G1–G4**; G2 runs the post-merge Night Sight denoise NN [9]. Do not cite "Google Photonic Engine". **[C]**
- No public Google source found for **XLAIDenoise, DNG+, "Mid-to-Semantic"**; treat as unverified codenames. NLM is Buades 2005, not Google. Tensor G3/G4 ISP internals are largely undisclosed. **[P]**

## 1. Insertion point
Add linear-domain LTM in `color.rs` after §1 (WB/CCM) and before §2 halation / §3 shoulder+OETF. Sharpen/clarity stay after OETF as today. DNG path already bypasses `grade_in_place`; keep it untonemapped.

## 2. Two-exposure exposure-fusion LTM — **[C]** HDR+ [1,2]; weights [3]
On linear luma `L=.2126R+.7152G+.0722B`:
1. Synthetic gamma-coded exposures: `I0=γ(L)`, `I1=γ(g·L)`, `g=anchor_gain` (AE gain already stored).
2. Weight `Wk=exp(−(Ik−.5)²/(2σ²))`, `σ≈.2`; HDR+ used **well-exposedness only** (contrast/saturation exponents 0). Normalize `Wk/=ΣW`.
3. Build Laplacian pyramids `Lp[Ik]`, Gaussian `Gp[Wk]`, 5–6 levels; `R_l=Σk Gp[Wk]_l·Lp[Ik]_l`; collapse → fused luma `F`; undo γ → `Flin`.
4. Ratio recolor (preserves hue/chroma): `s=(Flin+ε)/(L+ε)`, clamp `s∈[.5,4]`; `RGB*=RGB·s`.

Compute fusion at **¼ res**, upsample gain `s` with a guided filter [6] (Google used guided upsample in HDRNet/Portrait/LTM variants [4,8]): means via existing `box_blur3`; `a=Cov(I,s)/(Var(I)+εg)`, `b=mean(s)−a·mean(I)`, `q=mean(a)·I+mean(b)`, full-res `L` as guide, `εg≈1e-4`. This can replace the Gaussian clarity path.

## 3. Local-Laplacian clarity alternative — **[C]** method [5]
For luma `g0`, `d=|i−g0|`: `r(i)=g0+sign(i−g0)·{σr(d/σr)^α, d≤σr; σr+β(d−σr), d>σr}`, with `α≈.25` (detail boost), `β≈.5` (range compression); reconstruct from remapped pyramids. Halo-free clarity; gate with existing midtone mask `4Y(1−Y)`.

## 4. Sky / skin masks
- **Sky [C]** [7]: low-res CNN mask → erode ~3% of image diagonal → edge-aware upsample with weighted guided filter → sky-only WB/brightness/contrast/NR. No model? heuristic fallback **[P]**: HSV hue 200–260°, `B/R>1.05`, low local variance, upper-60% prior; feather via guided filter.
- **Skin [P]** (Real Tone is dataset/tuning [9], not a published mask): HSL `h∈[8,42]`, `s∈[.12,.6]`, `Y∈[.25,.85]`, intersect face boxes if available; guided-feather. Use masks as multipliers: skin → cut sharpen/clarity/LTM; sky → more chroma NR, less sharpen, controlled lift.

## 5. Adaptive sharpening (upgrade `color.rs` §4)
`d=Y−GσY` (`σ≈.8–1.2`). Mask `m=edge·noise·mid·protect`:
`edge=smoothstep(.01,.06,|d|)`; `noise=1−smoothstep(1,2.5,σmap/σ0)`; `mid=4Y(1−Y)`; `protect=(1−.8·Mskin)(1−.5·Msky)`.
`boost=λ·m·coring(d,.006)`; keep tanh limiter `.085`; add halo clamp: keep `Y+boost` within `μ3±o`, `o≈.04`, `μ3`=3×3 mean. Use two σ bands (HDR+ sharpens via a 3-level convolution-pyramid unsharp [2]). Thresholds **[P]**.

## 6. Highlight roll-off (upgrade `merge.rs` L524, `color.rs` L657)
Replace hard `.95` desaturation: `k=.65·smoothstep(.8,1.0,mx)`; `C←Y+(C−Y)(1−k)`. Keep ratio-preserving exponential shoulder on max channel. Add clipping mask `c=smoothstep(.98,1,mx)` that zeroes LTM gain and sharpen in clipped pixels. Capture-side underexposure is Google's primary highlight strategy [1]. **[C]**

## 7. Denoise / anti-watercolor
- Keep per-pixel `σmap` driving bilateral range (already); model variance `aL+b` (Poisson-Gaussian [2]). **[C]**
- Two-band texture safeguard **[P]**: after bilateral base `B`, add back `H=Y−B` soft-cored `H'=sign(H)max(|H|−kσ,0)`, `k≈1–1.5`, fraction `ρ≈.25–.5`.
- One bilateral pass only; chroma stronger than luma (already split); sharpen after denoise. Google optimizes natural texture, not max PSNR [2]. k-Sigma noise normalization only if an NN denoiser is added (Wang 2020, ~70 ms/MP on SD855; not Google). **[P]**

## 8. Ultra HDR gain-map export — **[C]** spec v1.1 [10,11]
From linear master `H` and SDR `S` (OETF of tonemap): `g=clamp(log2((H+offh)/(Slin+offs)),gmin,gmax)` on luma; `r=(g−gmin)/(gmax−gmin)`; store quarter-res grayscale JPEG + XMP `hdrgm:GainMapMin/Max`, `OffsetSDR/HDR=1/64`, `HDRCapacityMax`. Decode: `HDR=(S+offs)·2^((gmin(1−r)+gmax r)·w)−offh`, `w=clamp((log2 boost−capmin)/(capmax−capmin))`. New output format, no change to capture path.

## 9. Artifact checklist
Coarse pyramid LTM + guided upsample (no wide-Gaussian halos); exposure-only weights (no over-saturation); modest EV spread; masked/cored/clamped sharpen; single bilateral pass; blue-noise dither before 8-bit JPEG (HDR+ does [2]); inspect sky/skin/foliage at 100%.

## Status summary
**Confirmed:** §2 EF-LTM + ratio recolor; §4 sky CNN/guided-upsample; Tensor G2 NN denoise; Ultra HDR; HDR+ finishing (bilateral chroma, pyramid unsharp, hue shifts, dither); Photonic Engine attribution. **Speculative:** all numeric thresholds, heuristic masks, halo clamp, high-band add-back, k-Sigma port, G3/G4 internals, the three unverified codenames.

## References
1. Hasinoff et al. 2016, *Burst photography for HDR and low-light imaging*, https://hdrplusdata.org/hdrplus.pdf
2. Monod, Delon, Veit 2021, *Analysis/Implementation of HDR+*, https://doi.org/10.5201/ipol.2021.336
3. Mertens et al. 2009, *Exposure Fusion*, CGF 28(1), DOI 10.1111/j.1467-8659.2008.01171.x
4. Wronski 2022, *Exposure Fusion LTM*, https://bartwronski.com/2022/02/28/exposure-fusion-local-tonemapping-for-real-time-rendering/
5. Paris, Hasinoff, Kautz 2011, *Local Laplacian Filters*, ACM TOG 30(4)
6. He, Sun, Tang 2013, *Guided Image Filtering*, IEEE TPAMI 35(6)
7. Liba et al. 2020, *Sky Optimization*, arXiv:2006.10172
8. Google Research 2020, *Live HDR+*, https://research.google/blog/live-hdr-and-dual-exposure-controls-on-pixel-4-and-4a
9. Google 2023, *How Night Sight got faster*, https://blog.google/products-and-platforms/devices/pixel/night-sight-ai-faster ; Real Tone: https://blog.google/products-and-platforms/devices/pixel/pixel-7-camera
10. Android, *Ultra HDR Image Format v1.1*, https://developer.android.com/media/platform/hdr-image-format
11. Google Research 2024, *HDR photo editing with ML*, https://research.google/blog/hdr-photo-editing-with-machine-learning
12. Brooks et al. 2019 *Unprocessing* (CVPR); Wang et al. 2020 arXiv:2010.06935; Milanfar & Delbracio 2024 arXiv:2409.06219
