package com.dwip.vcam.data

import org.xmlpull.v1.XmlPullParser
import org.xmlpull.v1.XmlPullParserFactory
import java.io.StringReader
import java.util.Locale
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

data class HslShift(val hue: Float = 0f, val sat: Float = 0f, val lum: Float = 0f)

/**
 * Kotlin mirror of the engine's strict `<vcam_preset version="1">` schema.
 * Field names match engine/src/xml_preset.rs exactly; the Rust engine is the
 * source of truth and always re-clamps values on load.
 */
data class Preset(
    val id: String = "natural_clean",
    val name: String = "Natural Clean",
    // capture
    val mode: String = "natural",
    val burstFrames: Int = 5,
    val maxDetailFrames: Int = 15,
    val zsl: Boolean = true,
    val awb: Boolean = true,
    val jw: Boolean = true,
    val exposureBiasEv: Float = 0f,
    val raw: String = "auto",
    val front: String = "natural",
    // denoise
    val denoiseLuma: Float = 0.35f,
    val denoiseChroma: Float = 0.55f,
    val isoRampStart: Float = 1600f,
    val isoRampEnd: Float = 9600f,
    val temporal: Float = 0.7f,
    val deghost: Float = 1.0f,
    // tone
    val exposureEv: Float = 0f,
    val contrast: Float = 0f,
    val highlights: Float = 0f,
    val shadows: Float = 0f,
    val blacks: Float = 0f,
    val whites: Float = 0f,
    val shoulder: Float = 0.86f,
    // white balance
    val temperature: Float = 0f,
    val tint: Float = 0f,
    // color
    val vibrance: Float = 0f,
    val saturation: Float = 0f,
    val ccm: List<Float> = identityCcm(),
    val hsl: Map<String, HslShift> = BANDS.associateWith { HslShift() },
    // curve points (x to y)
    val curve: List<Pair<Float, Float>> = DEFAULT_CURVE,
    // effects
    val halation: Float = 0f,
    val halationThreshold: Float = 0.85f,
    val halationRadius: Float = 18f,
    // detail
    val sharpen: Float = 0.4f,
    val detailRadius: Float = 1.2f,
    val clarity: Float = 0f,
    // lut
    val lutFile: String = "none",
    val lutStrength: Float = 0f,
    // output
    val outputFormat: String = "jpeg",
    val jpegQuality: Int = 97,
    val chroma444: Boolean = true
) {
    fun withJw(enabled: Boolean): Preset = copy(jw = enabled)
    fun withId(newId: String, newName: String): Preset = copy(id = newId, name = newName)
    fun hslBand(band: String): HslShift = hsl[band] ?: HslShift()
    fun withBand(band: String, shift: HslShift): Preset = copy(hsl = hsl + (band to shift))
    fun withFormat(fmt: String): Preset = copy(outputFormat = fmt)

    /** Canonical XML understood by the Rust engine (formatting may differ from Rust's own writer). */
    fun toXml(): String {
        val sb = StringBuilder(2048)
        sb.append("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")
        sb.append("<vcam_preset version=\"1\" id=\"").append(esc(id)).append("\" name=\"").append(esc(name)).append("\">\n")
        sb.append("  <capture mode=\"${esc(mode)}\" burst_frames=\"$burstFrames\" max_detail_frames=\"$maxDetailFrames\" zsl=\"$zsl\" awb=\"$awb\" jw=\"$jw\" exposure_bias_ev=\"${f(exposureBiasEv)}\" raw=\"${esc(raw)}\" front=\"${esc(front)}\"/>\n")
        sb.append("  <denoise luma=\"${f(denoiseLuma)}\" chroma=\"${f(denoiseChroma)}\" iso_ramp_start=\"${f(isoRampStart)}\" iso_ramp_end=\"${f(isoRampEnd)}\" temporal=\"${f(temporal)}\" deghost=\"${f(deghost)}\"/>\n")
        sb.append("  <tone exposure_ev=\"${f(exposureEv)}\" contrast=\"${f(contrast)}\" highlights=\"${f(highlights)}\" shadows=\"${f(shadows)}\" blacks=\"${f(blacks)}\" whites=\"${f(whites)}\" shoulder=\"${f(shoulder)}\"/>\n")
        sb.append("  <white_balance temperature=\"${f(temperature)}\" tint=\"${f(tint)}\"/>\n")
        sb.append("  <color vibrance=\"${f(vibrance)}\" saturation=\"${f(saturation)}\">\n")
        val c = if (ccm.size >= 9) ccm else identityCcm()
        sb.append("    <ccm r00=\"${f(c[0])}\" r01=\"${f(c[1])}\" r02=\"${f(c[2])}\" r10=\"${f(c[3])}\" r11=\"${f(c[4])}\" r12=\"${f(c[5])}\" r20=\"${f(c[6])}\" r21=\"${f(c[7])}\" r22=\"${f(c[8])}\"/>\n")
        sb.append("    <hsl")
        for (band in BANDS) {
            val h = hslBand(band)
            sb.append(" ${band}_hue=\"${f(h.hue)}\" ${band}_sat=\"${f(h.sat)}\" ${band}_lum=\"${f(h.lum)}\"")
        }
        sb.append("/>\n  </color>\n")
        sb.append("  <tone_curve>\n")
        for (p in curve) sb.append("    <point x=\"${f(p.first)}\" y=\"${f(p.second)}\"/>\n")
        sb.append("  </tone_curve>\n")
        sb.append("  <effects halation=\"${f(halation)}\" halation_threshold=\"${f(halationThreshold)}\" halation_radius=\"${f(halationRadius)}\"/>\n")
        sb.append("  <detail sharpen=\"${f(sharpen)}\" radius=\"${f(detailRadius)}\" clarity=\"${f(clarity)}\"/>\n")
        sb.append("  <lut file=\"${esc(lutFile)}\" strength=\"${f(lutStrength)}\"/>\n")
        sb.append("  <output format=\"${esc(outputFormat)}\" jpeg_quality=\"$jpegQuality\" chroma_444=\"$chroma444\"/>\n")
        sb.append("</vcam_preset>\n")
        return sb.toString()
    }

    companion object {
        val BANDS = listOf("red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta")
        val DEFAULT_CURVE = listOf(0f to 0f, 0.25f to 0.25f, 0.5f to 0.5f, 0.75f to 0.75f, 1f to 1f)

        fun identityCcm(): List<Float> = listOf(1f, 0f, 0f, 0f, 1f, 0f, 0f, 0f, 1f)

        fun f(v: Float): String {
            if (v.isNaN() || v.isInfinite()) return "0.0"
            var s = String.format(Locale.US, "%.4f", v).trimEnd('0')
            if (s.endsWith('.')) s += "0"
            if (s == "-0.0") s = "0.0"
            return s
        }

        private fun esc(s: String): String = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;")
        private fun unesc(s: String): String = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")

        private fun attr(a: Map<String, String>, k: String, d: String): String = a[k] ?: d
        private fun attrF(a: Map<String, String>, k: String, d: Float): Float = a[k]?.toFloatOrNull() ?: d
        private fun attrI(a: Map<String, String>, k: String, d: Int): Int = a[k]?.toIntOrNull() ?: d
        private fun attrB(a: Map<String, String>, k: String, d: Boolean): Boolean = when (a[k]?.lowercase()) {
            "true", "1", "yes", "on" -> true
            "false", "0", "no", "off" -> false
            else -> d
        }

        /** Parse a vcam preset XML. Returns null on malformed or unsupported input. */
        fun parse(xml: String): Preset? {
            return try {
                val factory = XmlPullParserFactory.newInstance()
                factory.isNamespaceAware = false
                val parser = factory.newPullParser()
                parser.setInput(StringReader(xml))
                var event = parser.eventType
                var rootSeen = false
                var version = 1
                var id = "custom"
                var name = "Custom"
                var p = Preset()
                var inCurve = false
                val curve = mutableListOf<Pair<Float, Float>>()
                while (event != XmlPullParser.END_DOCUMENT) {
                    when (event) {
                        XmlPullParser.START_TAG -> {
                            val tag = parser.name
                            val a = HashMap<String, String>()
                            for (i in 0 until parser.attributeCount) a[parser.getAttributeName(i)] = parser.getAttributeValue(i)
                            if (!rootSeen) {
                                if (tag != "vcam_preset") return null
                                rootSeen = true
                                version = attrI(a, "version", 1)
                                if (version != 1) return null
                                id = attr(a, "id", "custom")
                                name = attr(a, "name", "Custom")
                            } else when (tag) {
                                "capture" -> p = p.copy(
                                    mode = attr(a, "mode", p.mode),
                                    burstFrames = attrI(a, "burst_frames", p.burstFrames),
                                    maxDetailFrames = attrI(a, "max_detail_frames", p.maxDetailFrames),
                                    zsl = attrB(a, "zsl", p.zsl),
                                    awb = attrB(a, "awb", p.awb),
                                    jw = attrB(a, "jw", p.jw),
                                    exposureBiasEv = attrF(a, "exposure_bias_ev", p.exposureBiasEv),
                                    raw = attr(a, "raw", p.raw),
                                    front = attr(a, "front", p.front)
                                )
                                "denoise" -> p = p.copy(
                                    denoiseLuma = attrF(a, "luma", p.denoiseLuma),
                                    denoiseChroma = attrF(a, "chroma", p.denoiseChroma),
                                    isoRampStart = attrF(a, "iso_ramp_start", p.isoRampStart),
                                    isoRampEnd = attrF(a, "iso_ramp_end", p.isoRampEnd),
                                    temporal = attrF(a, "temporal", p.temporal),
                                    deghost = attrF(a, "deghost", p.deghost)
                                )
                                "tone" -> p = p.copy(
                                    exposureEv = attrF(a, "exposure_ev", p.exposureEv),
                                    contrast = attrF(a, "contrast", p.contrast),
                                    highlights = attrF(a, "highlights", p.highlights),
                                    shadows = attrF(a, "shadows", p.shadows),
                                    blacks = attrF(a, "blacks", p.blacks),
                                    whites = attrF(a, "whites", p.whites),
                                    shoulder = attrF(a, "shoulder", p.shoulder)
                                )
                                "white_balance" -> p = p.copy(
                                    temperature = attrF(a, "temperature", p.temperature),
                                    tint = attrF(a, "tint", p.tint)
                                )
                                "color" -> p = p.copy(
                                    vibrance = attrF(a, "vibrance", p.vibrance),
                                    saturation = attrF(a, "saturation", p.saturation)
                                )
                                "ccm" -> {
                                    val keys = listOf("r00", "r01", "r02", "r10", "r11", "r12", "r20", "r21", "r22")
                                    p = p.copy(ccm = keys.mapIndexed { i, k -> attrF(a, k, p.ccm[i]) })
                                }
                                "hsl" -> {
                                    var newHsl = p.hsl
                                    for (band in BANDS) {
                                        newHsl = newHsl + (band to HslShift(attrF(a, "${band}_hue", 0f), attrF(a, "${band}_sat", 0f), attrF(a, "${band}_lum", 0f)))
                                    }
                                    p = p.copy(hsl = newHsl)
                                }
                                "effects" -> p = p.copy(
                                    halation = attrF(a, "halation", p.halation),
                                    halationThreshold = attrF(a, "halation_threshold", p.halationThreshold),
                                    halationRadius = attrF(a, "halation_radius", p.halationRadius)
                                )
                                "detail" -> p = p.copy(
                                    sharpen = attrF(a, "sharpen", p.sharpen),
                                    detailRadius = attrF(a, "radius", p.detailRadius),
                                    clarity = attrF(a, "clarity", p.clarity)
                                )
                                "lut" -> p = p.copy(lutFile = attr(a, "file", p.lutFile), lutStrength = attrF(a, "strength", p.lutStrength))
                                "output" -> p = p.copy(
                                    outputFormat = attr(a, "format", p.outputFormat),
                                    jpegQuality = attrI(a, "jpeg_quality", p.jpegQuality),
                                    chroma444 = attrB(a, "chroma_444", p.chroma444)
                                )
                                "tone_curve" -> inCurve = true
                                "point" -> if (inCurve) curve.add(attrF(a, "x", 0f) to attrF(a, "y", 0f))
                            }
                        }
                        XmlPullParser.END_TAG -> {
                            if (parser.name == "tone_curve") inCurve = false
                        }
                    }
                    event = parser.next()
                }
                if (!rootSeen) return null
                if (curve.size >= 2) p = p.copy(curve = curve.sortedBy { it.first })
                p.copy(id = id, name = name).clamped()
            } catch (t: Throwable) {
                null
            }
        }
    }

    /** Same clamping rules as the Rust engine (keeps UI sliders in valid ranges). */
    fun clamped(): Preset = copy(
        burstFrames = burstFrames.coerceIn(1, 30),
        maxDetailFrames = maxDetailFrames.coerceIn(1, 30),
        exposureBiasEv = exposureBiasEv.coerceIn(-3f, 3f),
        denoiseLuma = denoiseLuma.coerceIn(0f, 1f),
        denoiseChroma = denoiseChroma.coerceIn(0f, 1f),
        isoRampStart = isoRampStart.coerceIn(100f, 12800f),
        isoRampEnd = max(isoRampEnd, isoRampStart + 100f).coerceAtMost(25600f),
        temporal = temporal.coerceIn(0f, 1f),
        deghost = deghost.coerceIn(0.2f, 3f),
        exposureEv = exposureEv.coerceIn(-3f, 3f),
        contrast = contrast.coerceIn(-1f, 1f),
        highlights = highlights.coerceIn(-1f, 1f),
        shadows = shadows.coerceIn(-1f, 1f),
        blacks = blacks.coerceIn(-1f, 1f),
        whites = whites.coerceIn(-1f, 1f),
        shoulder = shoulder.coerceIn(0.6f, 0.98f),
        temperature = temperature.coerceIn(-1f, 1f),
        tint = tint.coerceIn(-1f, 1f),
        vibrance = vibrance.coerceIn(-1f, 1f),
        saturation = saturation.coerceIn(-1f, 1f),
        ccm = ccm.map { it.coerceIn(-2f, 2f) },
        halation = halation.coerceIn(0f, 1f),
        halationThreshold = halationThreshold.coerceIn(0f, 1f),
        halationRadius = halationRadius.coerceIn(2f, 64f),
        sharpen = sharpen.coerceIn(0f, 1f),
        detailRadius = detailRadius.coerceIn(0.5f, 3f),
        clarity = clarity.coerceIn(0f, 1f),
        lutStrength = lutStrength.coerceIn(0f, 1f),
        jpegQuality = jpegQuality.coerceIn(60, 100)
    )

    fun nearlyIdentityCurve(): Boolean =
        curve.size <= 2 && abs(curve.firstOrNull()?.first ?: 0f) < 1e-3f && abs(curve.lastOrNull()?.first ?: 1f - 1f) < 1e-3f
}
