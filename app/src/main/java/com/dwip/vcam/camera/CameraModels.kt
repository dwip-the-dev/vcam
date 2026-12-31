package com.dwip.vcam.camera

import android.graphics.Rect
import android.net.Uri
import android.util.SizeF

/** Hardware facts probed from CameraCharacteristics for the active camera. */
data class DeviceCaps(
    val cameraId: String,
    val isFront: Boolean,
    val rearId: String?,
    val frontId: String?,
    val supportsRaw: Boolean,
    val rawWidth: Int,
    val rawHeight: Int,
    val yuvWidth: Int,
    val yuvHeight: Int,
    val cfaIndex: Int,
    val blackLevel: Float,
    val whiteLevel: Float,
    val activeArray: Rect,
    val isoMin: Int,
    val isoMax: Int,
    val exposureMinNs: Long,
    val exposureMaxNs: Long,
    val minFocusDistance: Float,
    val hasOis: Boolean,
    val hardwareLevel: Int,
    val sensorOrientation: Int,
    val focalLength: Float,
    val aperture: Float,
    val sensorWidthMm: Float,
    val sensorHeightMm: Float,
    val maxDigitalZoom: Float,
    val afModes: List<Int>,
    val aeStep: Float,
    val hasFlash: Boolean,
    val model: String
)

/** Live exposure/focus readout from the repeating preview capture. */
data class LiveInfo(
    val iso: Int? = null,
    val exposureNs: Long? = null,
    val focusDiopters: Float? = null,
    val afState: Int? = null,
    val aeState: Int? = null,
    val frameMs: Float? = null
)

/** User-tunable manual controls. Null = auto. */
data class ManualControls(
    val iso: Int? = null,
    val exposureNs: Long? = null,
    val focusDistance: Float? = null,
    val aeLock: Boolean = false,
    val awbLock: Boolean = false,
    val afLocked: Boolean = false,
    val macro: Boolean = false,
    val exposureComp: Int = 0
)

/** What to capture when the shutter is pressed. */
data class CapturePlan(
    val frames: Int,
    val zoom: Float,
    val format: String,
    val jpegQuality: Int,
    val bracket: Boolean = false
)

data class CaptureOutcome(
    val uri: Uri?,
    val localPath: String,
    val displayName: String,
    val format: String,
    val totalMs: Long
)

interface CameraListener {
    fun onCapsChanged(caps: DeviceCaps?)
    fun onSessionReady(caps: DeviceCaps, isFront: Boolean)
    fun onSessionClosed()
    fun onLiveInfo(info: LiveInfo)
    fun onCaptureProgress(progress: Float, label: String)
    fun onCaptureComplete(outcome: CaptureOutcome)
    fun onCaptureFailed(message: String)
    /** Front camera could not be used: controller has already switched back to rear. */
    fun onFrontFallback(message: String)
    /** Non-fatal notice for a Material 3 snackbar. */
    fun onNotice(message: String)
}

fun SizeF?.toPairOrZero(): Pair<Float, Float> = if (this == null) 0f to 0f else width to height
