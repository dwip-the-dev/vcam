# iPhone Color Tuning — exact vcam knobs (engine `color.rs` semantics verified)

Target: iPhone 14/15/16 Natural look. Gen-2 semantic Photographic Styles are **16-only**; 14/15 use gen-1 Rich-Contrast/Vibrant/Warm/Cool, so global+8-band grading is the right approximation. Look: warm-not-orange skin (20–40° HSL [6][7]), teal-leaning sky, yellow-green desaturated foliage, lifted shadows, golden protected highlights, vibrance > saturation, low local contrast [1–5].

## Errors in current `iphone14_ultra_pixel.xml` + `iphone_magic.cube`

1. **Wrong hue signs.** HSL runs R0→Y60→G120→C180→B240; positive shifts toward cyan/blue. `green_hue=+.06` moves foliage 120→121.6 (away from yellow); `aqua_hue=+.05` moves aqua toward blue; generator `nh=h+6` repeats the bug (node 94°→96°). Use **negative** for yellow-green.
2. **Sat knobs contradict intent.** Overlapping bands give skin h30 **×1.21 sat** (orange +.14), sky h210 **×1.25**, foliage ×1.12 — despite the "calm skin, less sky/foliage sat" intent; the LUT then partly undoes it.
3. **Curve toe is not lifted:** (0.20,.18) is below identity (at x=.10 y=.087). Shadows get three lifts (slider .18 + curve + LUT); cube maps **(0,0,0)→(.022,.020,.024)**, a black floor (≈+.009 at strength .4) → milky blacks; white node →(1,.993,.973).
4. **CCM tilts neutrals green:** row sums 1.01/1.05/1.018; with WB (.08/−.01), neutral →(1.030,1.051,.997) pre-exposure. Use row-sum-1 CCM; warmth via WB.
5. **Double hue twists:** sky gets −4.0° HSL then −8° LUT (≈−3.2° after .4 blend) plus opposing sat. Make HSL primary; LUT tonal/split-tone only.
6. Generator hard windows and `min(S,.72)` make C0 seams; additive R/B warmth yellows neutral clouds. `sharpen .58*1.35≈.78` and `clarity .20` are too strong; `radius 1.1` rounds to kernel 1.
7. Some existing citations are AI-generated SEO pages with unverifiable ΔE (progradelist, tradegradetools, frameandfocal, alibaba, legen.uk, camerahitech); prefer [1–9].

## Recommended XML values

WB: `temperature="0.09" tint="-0.005"`. CCM (linear, row sums = 1.000; hue-preserving sat ≈1.06):

```
r00=1.063 r01=-0.057 r02=-0.006
r10=-0.017 r11= 1.023 r12=-0.006
r20=-0.017 r21=-0.057 r22= 1.074
```

Tone: `exposure_ev="0.08" contrast="0.15" highlights="-0.16" shadows="0.10" blacks="-0.02" whites="0.12" shoulder="0.86"`. (Engine scales: shadows ×.38, highlights ×.32, blacks/whites ×.14; contrast uses tanh pivot .46.)

PCHIP curve (lifted toe, near-linear mids, soft shoulder, white anchored):
`(0,0) (.10,.115) (.25,.27) (.50,.52) (.70,.715) (.85,.87) (1,1)` — all secant slopes positive, PCHIP stays monotone.

HSL (hue units ×26°, lum ×.16; overlapping bands accumulate — verified net effects below):

| band | hue | sat | lum | net target |
|---|---|---|---|---|
| red | +.03 | −.05 | +.02 | cheeks away from magenta |
| orange | +.05 | **−.08** | **+.22** | skin +1.3°, ×.88 sat, +.039 L |
| yellow | −.08 | −.04 | +.03 | gold 60→58° |
| green | **−.14** | **−.10** | +.02 | foliage 120→116°, ×.90 |
| aqua | −.05 | +.02 | +.01 | water toward teal |
| blue | −.18 | **−.08** | +.02 | sky ≈210→204°, ×.94 |
| purple | 0 | −.02 | 0 | restrained |
| magenta | 0 | −.04 | 0 | no pink skin push |

Verified combined band output: skin h30 → +1.3°, sat ×.88, L +.039; sky h210 → −5.9°, ×.94; foliage h100 → −3.6°, ×.90. Set `vibrance="0.14" saturation="0.02"`.

Effects/detail: `halation="0.08" halation_threshold="0.82" halation_radius="22"` (threshold is **linear** pre-shoulder; .82 lin ≈ .91 sRGB; glow tint is hardcoded 1/.55/.30). `sharpen="0.45" radius="1.0" clarity="0.12"` (amounts become .61 and .084; coring/limit already in code).

## 33³ `.cube` strategy

Keep 33³, red-fastest order (matches `Lut3D::parse`), sRGB display space, tetrahedral, **strength .30**. Regenerate with a corrected stdlib script:

- **Anchor endpoints** 0→0, 1→1; shadow lift gated to zero at V=0: `A·smoothstep(0,.08,V)·(1−smoothstep(.12,.35,V))`, cool-teal bias B>G>R (~.006/.003/0).
- **Color-only:** drop the piecewise value curve (shoulder+PCHIP already shape tone).
- Smoothstep-feathered windows: sky 200–255° `H−5°w`, `S×(1−.07w)`; foliage 85–140° **`H−5°w`** (toward yellow), `S×(1−.08w)`; skin 12–42° `H+.8°`, replace hard `min(S,.72)` with `S−.10·smoothstep(.55,.9,S)`.
- Golden highlights as **luma-preserving split-tone** (ratio-scale toward hue ≈43°, S .05–.09, mask Y .60–.92 and chroma), not additive R/B.
- Validate endpoints exact, sample skin/sky/foliage + ColorChecker, vectorscope skin 20–40°, no banding, 35937 entries.

## Citations

1. Apple Support, *Latest-gen Photographic Styles* (semantic color; Tone/Color/Palette): https://support.apple.com/guide/iphone/use-latest-generation-photographic-styles-iph629d2cd37/18.0/ios/18.0
2. PetaPixel 2024-10-24, *Next-Gen Photographic Styles* (local highlight/shadow color, skin model): https://petapixel.com/2024/10/24/how-apples-next-gen-photographic-styles-transform-iphone-photography
3. CNET, *Newer Photographic Styles* (depth/skin separation; Dramatic makes skies teal): https://cnet.com/tech/mobile/apple-latest-gen-photographic-styles-on-iphone
4. MacRumors 2024-09-30, *iPhone 16 Photographic Styles* (Tone/Color/Palette = brightness/sat/intensity): https://macrumors.com/guide/iphone-16-photographic-styles
5. DXOMARK, *iPhone 15 Pro Camera Test* (natural skin; slightly warm WB low light): https://dxomark.com/apple-iphone-15-pro-camera-test
6. The Editing Studio, *Natural Skin Tones in Lightroom* (Orange Lum +8–15, Sat 0…−12, Hue −3…+5; Red Sat −5…−10; highlight 40–50°/5–10; Clarity 0…−10; halve on phone JPEGs): https://theeditingstudio.co/blog/best-iphone-settings-natural-skin-tones
7. Luttie, *Color-correct skin tones* (skin ≈20–40° HSL; scope line ≈123°): https://luttie.app/blog/how-to-color-correct-skin-tones
8. Adobe, *Lightroom Classic Vectorscope*: https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/analyze-color-tones-using-vectorscope.html
9. How-To Geek 2021, *How Photographic Styles Work* (skin preserved while sky/foliage shift): https://www.howtogeek.com/755572/how-apples-photographic-styles-work-on-iphone/
10. Internal: `engine/src/color.rs`, `engine/src/xml_preset.rs`, `scripts/gen_iphone_magic_lut.py`.
