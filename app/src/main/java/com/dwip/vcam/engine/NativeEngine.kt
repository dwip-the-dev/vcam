package com.dwip.vcam.engine

/**
 * JNI bridge to the Rust + C/NEON engine (libvcam_engine.so).
 *
 * All heavy work happens natively. The streaming burst API is used on device so
 * that a 3..30 frame RAW burst never holds more than one raw frame + fixed-size
 * accumulators in memory at a time.
 */
object NativeEngine {

    init {
        System.loadLibrary("vcam_engine")
    }

    external fun nativeVersion(): String
    external fun nativeEngineInfo(): String
    external fun nativeLastStats(): String
    external fun nativeDefaultPreset(): String
    external fun nativeValidatePreset(xml: String): String

    external fun nativeBurstCreate(
        width: Int, height: Int, cfa: Int, black: Float, white: Float,
        ccm: FloatArray, presetXml: String, lutDir: String, bracket: Boolean, zoom: Float
    ): Long

    /** @return 1 = accepted (or reference), 2 = rejected blurry, 3 = rejected unaligned, 0 = error (exception thrown) */
    external fun nativeBurstAddFrame(
        handle: Long, raw: ByteArray, iso: Float, exposureNs: Long,
        wbR: Float, wbG: Float, wbB: Float
    ): Int

    /** Consumes the session handle (do not use it afterwards). rotateCw = quarter turns clockwise for upright output. */
    external fun nativeBurstFinish(handle: Long, format: String, jpegQuality: Int, rotateCw: Int): ByteArray
    external fun nativeBurstDestroy(handle: Long)

    external fun nativeProcessRearBurst(
        frames: Array<ByteArray>, metas: FloatArray,
        width: Int, height: Int, cfa: Int, black: Float, white: Float,
        ccm: FloatArray, presetXml: String, lutDir: String,
        zoom: Float, format: String, jpegQuality: Int, bracket: Boolean
    ): ByteArray

    external fun nativeProcessFrontYuv(
        y: ByteArray, u: ByteArray, v: ByteArray,
        width: Int, height: Int, yStride: Int,
        presetXml: String, lutDir: String, quality: Int, rotateCw: Int
    ): ByteArray

    external fun nativePreviewCreate(image: ByteArray, maxDim: Int): Long
    external fun nativePreviewGrade(handle: Long, presetXml: String, lutDir: String, quality: Int): ByteArray
    external fun nativePreviewInfo(handle: Long): String
    external fun nativePreviewDestroy(handle: Long)
    external fun nativePreviewGradeImage(
        image: ByteArray, presetXml: String, lutDir: String, maxDim: Int, quality: Int
    ): ByteArray

    /** Returns canonical XML for a valid preset, or null if the XML is invalid. */
    fun validatePreset(xml: String): String? = runCatching {
        val out = nativeValidatePreset(xml)
        if (out.startsWith("ERROR:")) null else out
    }.getOrNull()

    fun safeVersion(): String = runCatching { nativeVersion() }.getOrDefault("unavailable")
    fun safeEngineInfo(): String = runCatching { nativeEngineInfo() }.getOrDefault("{}")
    fun safeLastStats(): String = runCatching { nativeLastStats() }.getOrDefault("{}")
}
