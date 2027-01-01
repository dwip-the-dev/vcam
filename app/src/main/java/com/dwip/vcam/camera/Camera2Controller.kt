package com.dwip.vcam.camera

import android.content.ContentValues
import android.content.Context
import android.graphics.ImageFormat
import android.media.MediaRecorder
import android.net.Uri
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import android.graphics.Rect
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.CaptureResult
import android.hardware.camera2.TotalCaptureResult
import android.hardware.camera2.params.MeteringRectangle
import android.hardware.camera2.params.OutputConfiguration
import android.hardware.camera2.params.SessionConfiguration
import android.media.Image
import android.media.ImageReader
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.util.Size
import android.view.Surface
import com.dwip.vcam.data.MediaStoreSaver
import com.dwip.vcam.engine.NativeEngine
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/**
 * Crash-proof Camera2 controller tuned for vivo / MediaTek devices.
 *
 * Rear camera:
 *  - RAW_SENSOR (RAW10 in 16-bit containers, 4096x3072 on V2420) bursts for the
 *    native merge engine, captured in batches with captureBurst().
 *  - Automatic fallback to YUV_420_888 if RAW cannot be configured or stalls.
 * Front camera:
 *  - strictly YUV_420_888 single-frame, no RAW, no bursts, no HDR buffers.
 *  - any open/configure/device error falls back to the rear camera gracefully.
 */
class Camera2Controller(
    private val context: Context,
    private val listener: CameraListener,
    private val lutDirProvider: () -> String
) {
    companion object {
        private const val TAG = "vcam"
        private const val BATCH = 4
        const val CFA_RGGB = 0
    }

    private val manager = context.getSystemService(Context.CAMERA_SERVICE) as CameraManager
    private val thread = HandlerThread("vcam-camera").apply { start() }
    private val handler = Handler(thread.looper)
    private val main = Handler(Looper.getMainLooper())

    private var previewSurface: Surface? = null
    @Volatile private var facing: Int = CameraCharacteristics.LENS_FACING_BACK
    @Volatile private var currentCaps: DeviceCaps? = null
    private var characteristics: CameraCharacteristics? = null
    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var captureReader: ImageReader? = null
    private var captureReaderIsRaw = false
    private var captureReaderFormat = 0
    private var deviceGen = 0

    @Volatile private var useRawForRear = true
    @Volatile private var lastResult: TotalCaptureResult? = null
    @Volatile private var lastFocusDistance = 0f
    private var lastLiveUpdate = 0L

    @Volatile var manual: ManualControls = ManualControls()
        set(value) {
            field = value
            handler.post { updateRepeatingRequest() }
        }
    @Volatile var zoom: Float = 1f
        set(value) {
            field = value.coerceIn(1f, 4f)
            handler.post { updateRepeatingRequest() }
        }

    /** LED torch for preview (Quick settings "Torch"). */
    @Volatile var torchOn: Boolean = false
        set(value) {
            field = value
            handler.post { updateRepeatingRequest() }
        }

    /** 0 = off, 1 = auto flash, 2 = always flash for still captures. */
    @Volatile var stillFlashMode: Int = 0

    // ---- video recording state ----
    @Volatile private var pendingVideoStart = false
    private var recorder: MediaRecorder? = null
    private var videoPfd: ParcelFileDescriptor? = null
    private var videoUri: Uri? = null
    @Volatile private var isRecording = false
    @Volatile private var recordingStartMs = 0L

    private val rawQueue = LinkedBlockingQueue<Image>()
    private val yuvQueue = LinkedBlockingQueue<Image>()
    private val resultsByTs = ConcurrentHashMap<Long, TotalCaptureResult>()

    @Volatile private var capturing = false
    @Volatile private var captureStartMs = 0L
    @Volatile private var pendingCaptureJob: CaptureJob? = null
    @Volatile private var pendingFallbackJob: CaptureJob? = null
    private val captureExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "vcam-capture").apply { isDaemon = true }
    }

    private data class CaptureJob(
        val plan: CapturePlan,
        val presetXml: String,
        val quality: Int,
        val isFront: Boolean,
        val useYuv: Boolean
    )

    private data class FrameMeta(val iso: Float, val exposureNs: Long, val wbR: Float, val wbB: Float)

    // ------------------------------------------------------------------
    // Lifecycle
    // ------------------------------------------------------------------

    /** Chosen preview buffer size in sensor orientation (for aspect-correct TextureView transform). */
    @Volatile var previewSize: Size? = null
        private set

    /** Clockwise rotation needed to display preview buffers upright. */
    val previewRotationDegrees: Int
        get() = currentCaps?.sensorOrientation ?: 90

    fun previewInfo(): String =
        "buffer=${previewSize?.width ?: 0}x${previewSize?.height ?: 0} sensorRot=$previewRotationDegrees caps=${currentCaps?.cameraId}"

    /** Attach the preview SurfaceTexture (e.g. from a TextureView). */
    fun attachPreview(surfaceTexture: SurfaceTexture, width: Int, height: Int) {
        previewSurface?.release()
        // Pick a sane ~1080p preview buffer size in sensor coordinates and tell
        // the SurfaceTexture about it so the TextureView transform knows the exact
        // buffer aspect (prevents stretched / weirdly cropped previews).
        val chosen = runCatching {
            val chars = characteristics ?: manager.getCameraCharacteristics(facingCameraId())
            val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            val sizes = map?.getOutputSizes(SurfaceTexture::class.java) ?: emptyArray()
            // vivo/MediaTek HAL rotates SurfaceTexture (PRIVATE) preview frames to
            // display orientation, so prefer a portrait buffer that matches the card.
            sizes.filter { it.width.toLong() * it.height <= 2_600_000L }
                .sortedWith(
                    compareBy<Size> { if (it.height >= it.width) 0 else 1 }
                        .thenByDescending { it.width.toLong() * it.height }
                )
                .firstOrNull() ?: sizes.firstOrNull()
        }.getOrNull()
        if (chosen != null) {
            runCatching { surfaceTexture.setDefaultBufferSize(chosen.width, chosen.height) }
            previewSize = chosen
            Log.i(TAG, "preview buffer chosen=${chosen.width}x${chosen.height} sensorRot=${currentCaps?.sensorOrientation}")
        }
        previewSurface = Surface(surfaceTexture)
        handler.post {
            if (device == null) openInternal(facing) else updateRepeatingRequest()
        }
    }

    private fun facingCameraId(): String =
        if (facing == CameraCharacteristics.LENS_FACING_FRONT) {
            currentCaps?.frontId ?: findCameraId(facing) ?: "1"
        } else {
            currentCaps?.rearId ?: findCameraId(facing) ?: "0"
        }

    fun detachPreview() {
        handler.post {
            deviceGen++
            closeInternal(notify = true)
            previewSurface?.release()
            previewSurface = null
        }
    }

    fun release() {
        try {
            handler.post {
                deviceGen++
                closeInternal(notify = false)
                previewSurface?.release()
                previewSurface = null
            }
            thread.quitSafely()
            captureExecutor.shutdownNow()
        } catch (_: Throwable) {
        }
    }

    fun switchFacing() {
        if (capturing || isRecording || pendingVideoStart) {
            main.post { listener.onNotice("Hold on — capture in progress") }
            return
        }
        handler.post {
            Log.i(TAG, "switchFacing: ${facing} -> ${if (facing == CameraCharacteristics.LENS_FACING_BACK) "FRONT" else "REAR"}")
            val next = if (facing == CameraCharacteristics.LENS_FACING_BACK) {
                CameraCharacteristics.LENS_FACING_FRONT
            } else {
                CameraCharacteristics.LENS_FACING_BACK
            }
            // Clean teardown + recreation via openInternal (increments gen, closes old session/reader).
            openInternal(next)
        }
    }

    /** Re-probe and reopen the current camera (used after permissions are granted). */
    fun start() {
        handler.post {
            if (device == null && previewSurface != null) openInternal(facing)
        }
    }

    // ------------------------------------------------------------------
    // Camera probing / selection
    // ------------------------------------------------------------------

    private fun findCameraId(targetFacing: Int): String? {
        val ids = try {
            manager.cameraIdList
        } catch (t: Throwable) {
            return null
        }
        data class Cand(val id: String, val chars: CameraCharacteristics, val score: Long)
        val cands = ids.mapNotNull { id ->
            val chars = runCatching { manager.getCameraCharacteristics(id) }.getOrNull() ?: return@mapNotNull null
            if (chars.get(CameraCharacteristics.LENS_FACING) != targetFacing) return@mapNotNull null
            val caps = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES) ?: IntArray(0)
            val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            val active = chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE)
            val area = active?.let { it.width().toLong() * it.height() } ?: 0L
            // Ignore dummy depth / helper sensors (tiny arrays, no backward compatibility).
            val backward = caps.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_BACKWARD_COMPATIBLE)
            if (!backward && area < 4_000_000L) return@mapNotNull null
            if (area in 1..500_000L) return@mapNotNull null
            val rawArea = if (caps.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_RAW)) {
                runCatching { map?.getOutputSizes(ImageFormat.RAW_SENSOR)?.maxOfOrNull { it.width.toLong() * it.height } ?: 0L }.getOrDefault(0L)
            } else 0L
            var score = rawArea * 8 + area
            if (backward) score += 1_000_000_000L
            if (id == "0" && targetFacing == CameraCharacteristics.LENS_FACING_BACK) score += 1
            Cand(id, chars, score)
        }
        return cands.maxByOrNull { it.score }?.id
    }

    private fun probeCamera(id: String, chars: CameraCharacteristics): DeviceCaps {
        val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
        val caps = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES) ?: IntArray(0)
        val isFront = chars.get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_FRONT
        // Front camera: never expose RAW; only probe YUV_420_888.
        val rawSizes: Array<Size> = if (isFront) emptyArray() else runCatching { map?.getOutputSizes(ImageFormat.RAW_SENSOR) ?: emptyArray() }.getOrDefault(emptyArray())
        val yuvSizes: Array<Size> = runCatching { map?.getOutputSizes(ImageFormat.YUV_420_888) ?: emptyArray() }.getOrDefault(emptyArray())
        val active = chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE) ?: Rect(0, 0, 0, 0)
        val rawMax = rawSizes.maxByOrNull { it.width.toLong() * it.height }
        val supportsRaw = !isFront && caps.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_RAW) && rawMax != null
        val yuvMax = yuvSizes.filter { it.width.toLong() * it.height <= 9_000_000L }.maxByOrNull { it.width.toLong() * it.height }
            ?: yuvSizes.maxByOrNull { it.width.toLong() * it.height }
        val black = chars.get(CameraCharacteristics.SENSOR_BLACK_LEVEL_PATTERN)?.let { blp ->
            (blp.getOffsetForIndex(0, 0) + blp.getOffsetForIndex(1, 0) +
                blp.getOffsetForIndex(0, 1) + blp.getOffsetForIndex(1, 1)) / 4f
        } ?: 64f
        val white = (chars.get(CameraCharacteristics.SENSOR_INFO_WHITE_LEVEL) ?: 1023).toFloat()
        val cfaRaw = chars.get(CameraCharacteristics.SENSOR_INFO_COLOR_FILTER_ARRANGEMENT) ?: 1
        // Camera2: RGGB=1, GRBG=2, GBRG=3, BGGR=4 → engine index 0..3
        val cfaIndex = (cfaRaw - 1).coerceIn(0, 3)
        val isoRange = chars.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)
        val expRange = chars.get(CameraCharacteristics.SENSOR_INFO_EXPOSURE_TIME_RANGE)
        val oisModes = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_OPTICAL_STABILIZATION) ?: IntArray(0)
        val afModes = chars.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES)?.toList() ?: emptyList()
        val sizePair = chars.get(CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)
        val focals = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)
        val apers = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_APERTURES)
        return DeviceCaps(
            cameraId = id,
            isFront = isFront,
            rearId = findCameraId(CameraCharacteristics.LENS_FACING_BACK),
            frontId = findCameraId(CameraCharacteristics.LENS_FACING_FRONT),
            supportsRaw = supportsRaw,
            rawWidth = rawMax?.width ?: 0,
            rawHeight = rawMax?.height ?: 0,
            yuvWidth = yuvMax?.width ?: 1920,
            yuvHeight = yuvMax?.height ?: 1080,
            cfaIndex = cfaIndex,
            blackLevel = black,
            whiteLevel = white,
            activeArray = active,
            isoMin = isoRange?.lower ?: 100,
            isoMax = isoRange?.upper ?: 3200,
            exposureMinNs = expRange?.lower ?: 100_000L,
            exposureMaxNs = expRange?.upper ?: 100_000_000L,
            minFocusDistance = chars.get(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE) ?: 0f,
            hasOis = oisModes.contains(CameraMetadata.LENS_OPTICAL_STABILIZATION_MODE_ON),
            hardwareLevel = chars.get(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL) ?: 0,
            sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90,
            focalLength = focals?.firstOrNull() ?: 0f,
            aperture = apers?.firstOrNull() ?: 0f,
            sensorWidthMm = sizePair?.width ?: 0f,
            sensorHeightMm = sizePair?.height ?: 0f,
            maxDigitalZoom = chars.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM) ?: 1f,
            afModes = afModes,
            aeStep = chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP)?.toFloat() ?: 0.1f,
            hasFlash = chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true,
            model = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
        )
    }

    // ------------------------------------------------------------------
    // Open / close / session creation
    // ------------------------------------------------------------------

    private fun openInternal(targetFacing: Int) {
        deviceGen++
        val gen = deviceGen
        closeInternal(notify = false)
        facing = targetFacing
        if (previewSurface == null) {
            return
        }
        val id = findCameraId(targetFacing)
        if (id == null) {
            handleCameraUnavailable(targetFacing, "No camera for facing $targetFacing")
            return
        }
        val chars = try {
            manager.getCameraCharacteristics(id)
        } catch (t: Throwable) {
            handleCameraUnavailable(targetFacing, t.message ?: "characteristics failed")
            return
        }
        val caps = runCatching { probeCamera(id, chars) }.getOrNull()
        if (caps == null) {
            handleCameraUnavailable(targetFacing, "probe failed")
            return
        }
        if (caps.isFront && (caps.yuvWidth <= 0 || caps.yuvHeight <= 0)) {
            handleCameraUnavailable(targetFacing, "front camera has no YUV_420_888 output")
            return
        }
        characteristics = chars
        currentCaps = caps
        main.post { listener.onCapsChanged(caps) }
        try {
            @Suppress("MissingPermission")
            manager.openCamera(id, makeDeviceCallback(gen), handler)
        } catch (t: Throwable) {
            Log.w(TAG, "openCamera($id) failed: ${t.message}")
            handleCameraUnavailable(targetFacing, t.message ?: "openCamera failed")
        }
    }

    private fun handleCameraUnavailable(targetFacing: Int, reason: String) {
        Log.w(TAG, "handleCameraUnavailable facing=$targetFacing reason=$reason")
        if (targetFacing == CameraCharacteristics.LENS_FACING_FRONT) {
            main.post { listener.onFrontFallback("Front camera unavailable — using rear camera") }
            // Avoid re-entering if we are already on rear.
            if (facing != CameraCharacteristics.LENS_FACING_BACK) {
                openInternal(CameraCharacteristics.LENS_FACING_BACK)
            }
        } else {
            main.post {
                listener.onNotice("Rear camera unavailable ($reason)")
                listener.onCapsChanged(null)
            }
        }
    }

    private fun makeDeviceCallback(gen: Int) = object : CameraDevice.StateCallback() {
        override fun onOpened(camera: CameraDevice) {
            if (gen != deviceGen) {
                runCatching { camera.close() }
                return
            }
            device = camera
            try {
                createSession(camera, gen)
            } catch (t: Throwable) {
                Log.w(TAG, "createSession threw on open: ${t.message}")
                runCatching { camera.close() }
                device = null
                handler.post { handleDeviceLoss(gen, "Camera session failed: ${t.message}") }
            }
        }

        override fun onDisconnected(camera: CameraDevice) {
            runCatching { camera.close() }
            if (gen != deviceGen) return
            device = null
            Log.w(TAG, "VCAM_FRAME camera disconnected gen=$gen")
            handler.post { handleDeviceLoss(gen, "Camera disconnected") }
        }

        override fun onError(camera: CameraDevice, error: Int) {
            runCatching { camera.close() }
            if (gen != deviceGen) return
            device = null
            Log.w(TAG, "VCAM_FRAME camera onError=$error gen=$gen")
            handler.post { handleDeviceLoss(gen, "Camera device error $error") }
        }
    }

    private fun handleDeviceLoss(gen: Int, message: String) {
        if (gen != deviceGen) return
        val wasFront = facing == CameraCharacteristics.LENS_FACING_FRONT
        Log.w(TAG, "handleDeviceLoss: $message wasFront=$wasFront")
        closeInternal(notify = true)
        main.post { listener.onNotice(message) }
        if (wasFront) {
            main.post { listener.onFrontFallback("Front camera error — using rear camera") }
            openInternal(CameraCharacteristics.LENS_FACING_BACK)
        }
    }

    private fun closeInternal(notify: Boolean) {
        val oldSession = session
        val oldDevice = device
        session = null
        device = null
        runCatching { oldSession?.stopRepeating() }
        runCatching { oldSession?.abortCaptures() }
        runCatching { oldSession?.close() }
        runCatching { oldDevice?.close() }
        val reader = captureReader
        captureReader = null
        captureReaderIsRaw = false
        captureReaderFormat = 0
        drainQueues()
        runCatching { reader?.close() }
        resultsByTs.clear()
        lastResult = null
        if (notify) main.post { listener.onSessionClosed() }
    }

    private fun drainQueues() {
        while (true) {
            val img = rawQueue.poll() ?: break
            runCatching { img.close() }
        }
        while (true) {
            val img = yuvQueue.poll() ?: break
            runCatching { img.close() }
        }
    }

    private val imageListener = ImageReader.OnImageAvailableListener { reader ->
        val img = try {
            reader.acquireNextImage()
        } catch (t: Throwable) {
            null
        } ?: return@OnImageAvailableListener
        if (reader === captureReader) {
            if (captureReaderIsRaw) {
                if (!rawQueue.offer(img)) runCatching { img.close() }
            } else {
                if (!yuvQueue.offer(img)) runCatching { img.close() }
            }
        } else {
            runCatching { img.close() }
        }
    }

    private fun createSession(camera: CameraDevice, gen: Int) {
        val surf = previewSurface
        if (gen != deviceGen || surf == null) {
            runCatching { camera.close() }
            device = null
            return
        }
        val caps = currentCaps ?: return
        if (pendingVideoStart) {
            createVideoSession(camera, gen, surf, caps)
            return
        }
        try {
            // Front camera is strictly YUV_420_888 single-frame: never RAW, never bursts.
            val rawMode = !caps.isFront && caps.supportsRaw && useRawForRear
            if (caps.isFront) {
                Log.i(TAG, "VCAM_FRAME front path: forcing YUV_420_888 single-frame (no RAW)")
            }
            val reader: ImageReader
            if (rawMode) {
                reader = ImageReader.newInstance(caps.rawWidth, caps.rawHeight, ImageFormat.RAW_SENSOR, BATCH + 2)
                captureReaderFormat = ImageFormat.RAW_SENSOR
            } else {
                reader = ImageReader.newInstance(caps.yuvWidth, caps.yuvHeight, ImageFormat.YUV_420_888, 3)
                captureReaderFormat = ImageFormat.YUV_420_888
            }
            captureReaderIsRaw = rawMode
            reader.setOnImageAvailableListener(imageListener, handler)
            captureReader = reader
            val surfaces = listOf(surf, reader.surface)
            val callback = object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(s: CameraCaptureSession) {
                    if (gen != deviceGen || device == null) {
                        runCatching { s.close() }
                        return
                    }
                    session = s
                    updateRepeatingRequest()
                    val c = currentCaps
                    if (c != null) main.post { listener.onSessionReady(c, c.isFront) }
                    val fallback = pendingFallbackJob
                    if (fallback != null) {
                        pendingFallbackJob = null
                        captureExecutor.execute { runYuvCapture(fallback) }
                    }
                }

                override fun onConfigureFailed(s: CameraCaptureSession) {
                    if (gen != deviceGen) return
                    configureFailed(gen, rawMode)
                }
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val config = SessionConfiguration(
                    SessionConfiguration.SESSION_REGULAR,
                    surfaces.map { OutputConfiguration(it) },
                    { r -> handler.post(r) },
                    callback
                )
                camera.createCaptureSession(config)
            } else {
                @Suppress("DEPRECATION")
                camera.createCaptureSession(surfaces, callback, handler)
            }
        } catch (t: Throwable) {
            Log.w(TAG, "createSession failed: ${t.message}")
            configureFailed(gen, captureReaderIsRaw)
        }
    }

    private fun configureFailed(gen: Int, wasRaw: Boolean) {
        if (gen != deviceGen) return
        Log.w(TAG, "configureFailed gen=$gen wasRaw=$wasRaw facing=$facing")
        closeInternal(notify = true)
        when {
            facing == CameraCharacteristics.LENS_FACING_FRONT -> {
                main.post { listener.onFrontFallback("Front camera stream failed — using rear camera") }
                openInternal(CameraCharacteristics.LENS_FACING_BACK)
            }
            wasRaw -> {
                main.post { listener.onNotice("RAW stream unavailable — switching to YUV") }
                useRawForRear = false
                openInternal(CameraCharacteristics.LENS_FACING_BACK)
            }
            else -> main.post {
                listener.onNotice("Camera session configuration failed")
                listener.onCapsChanged(null)
            }
        }
    }

    // ------------------------------------------------------------------
    // Requests
    // ------------------------------------------------------------------

    private fun applyCropRegion(b: CaptureRequest.Builder) {
        val chars = characteristics ?: return
        val active = chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE) ?: return
        val z = zoom.coerceAtLeast(1f)
        val cw = (active.width() / z).toInt().coerceAtLeast(2)
        val ch = (active.height() / z).toInt().coerceAtLeast(2)
        val cx = active.left + (active.width() - cw) / 2
        val cy = active.top + (active.height() - ch) / 2
        b.set(CaptureRequest.SCALER_CROP_REGION, Rect(cx, cy, cx + cw, cy + ch))
    }

    private fun buildRequest(template: Int, targets: List<Surface>): CaptureRequest.Builder {
        val dev = device ?: throw IllegalStateException("Camera device is not open")
        val chars = characteristics ?: throw IllegalStateException("Missing camera characteristics")
        val caps = currentCaps
        val b = dev.createCaptureRequest(template)
        for (t in targets) b.addTarget(t)
        val m = manual

        val isoMin = caps?.isoMin ?: 100
        val isoMax = caps?.isoMax ?: 3200
        val expMin = caps?.exposureMinNs ?: 100_000L
        val expMax = caps?.exposureMaxNs ?: 1_000_000_000L

        val flashAvailable = chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true
        val isPreviewTemplate = template == CameraDevice.TEMPLATE_PREVIEW || template == CameraDevice.TEMPLATE_RECORD
        if (isPreviewTemplate && torchOn && flashAvailable) {
            b.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_ON)
            b.set(CaptureRequest.FLASH_MODE, CameraMetadata.FLASH_MODE_TORCH)
        }
        val manualExposure = m.iso != null || m.exposureNs != null
        if (manualExposure) {
            val lastIso = lastResult?.get(CaptureResult.SENSOR_SENSITIVITY) ?: 200
            val lastExp = lastResult?.get(CaptureResult.SENSOR_EXPOSURE_TIME) ?: 10_000_000L
            val iso = (m.iso ?: lastIso).coerceIn(isoMin, isoMax)
            val expNs = (m.exposureNs ?: lastExp).coerceIn(expMin, expMax)
            b.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_OFF)
            b.set(CaptureRequest.SENSOR_SENSITIVITY, iso)
            b.set(CaptureRequest.SENSOR_EXPOSURE_TIME, expNs)
            b.set(CaptureRequest.SENSOR_FRAME_DURATION, max(expNs + 8_000_000L, 33_333_333L).coerceAtMost(1_000_000_000L))
            b.set(CaptureRequest.CONTROL_AE_LOCK, false)
        } else {
            var aeMode = CameraMetadata.CONTROL_AE_MODE_ON
            if (!isPreviewTemplate && flashAvailable && stillFlashMode > 0 && !torchOn) {
                aeMode = if (stillFlashMode == 2) CameraMetadata.CONTROL_AE_MODE_ON_ALWAYS_FLASH else CameraMetadata.CONTROL_AE_MODE_ON_AUTO_FLASH
                b.set(CaptureRequest.FLASH_MODE, CameraMetadata.FLASH_MODE_SINGLE)
            }
            b.set(CaptureRequest.CONTROL_AE_MODE, aeMode)
            val range = chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE)
            val comp = m.exposureComp.coerceIn(range?.lower ?: 0, range?.upper ?: 0)
            b.set(CaptureRequest.CONTROL_AE_EXPOSURE_COMPENSATION, comp)
            b.set(CaptureRequest.CONTROL_AE_LOCK, m.aeLock && aeMode == CameraMetadata.CONTROL_AE_MODE_ON)
        }

        b.set(CaptureRequest.CONTROL_AWB_MODE, CameraMetadata.CONTROL_AWB_MODE_AUTO)
        b.set(CaptureRequest.CONTROL_AWB_LOCK, m.awbLock)

        val afModes = caps?.afModes ?: emptyList()
        val manualFocus = m.focusDistance != null || m.afLocked
        when {
            manualFocus -> {
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_OFF)
                val d = (m.focusDistance ?: lastFocusDistance).coerceIn(0f, caps?.minFocusDistance ?: 0f)
                b.set(CaptureRequest.LENS_FOCUS_DISTANCE, d)
            }
            m.macro -> {
                if (afModes.contains(CameraMetadata.CONTROL_AF_MODE_MACRO)) {
                    b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_MACRO)
                } else {
                    // Macro focus bias: drive the lens to its closest focus distance.
                    b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_OFF)
                    b.set(CaptureRequest.LENS_FOCUS_DISTANCE, (caps?.minFocusDistance ?: 0f).coerceAtLeast(0f))
                }
            }
            afModes.contains(CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_PICTURE) -> {
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
            }
            afModes.contains(CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO) -> {
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO)
            }
            afModes.isNotEmpty() && afModes.contains(CameraMetadata.CONTROL_AF_MODE_AUTO) -> {
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_AUTO)
            }
        }
        applyCropRegion(b)
        return b
    }

    private val previewCallback = object : CameraCaptureSession.CaptureCallback() {
        override fun onCaptureCompleted(session: CameraCaptureSession, request: CaptureRequest, result: TotalCaptureResult) {
            lastResult = result
            val now = SystemClock.uptimeMillis()
            if (now - lastLiveUpdate >= 120) {
                lastLiveUpdate = now
                val fd = result.get(CaptureResult.LENS_FOCUS_DISTANCE) ?: 0f
                lastFocusDistance = fd
                val info = LiveInfo(
                    iso = result.get(CaptureResult.SENSOR_SENSITIVITY),
                    exposureNs = result.get(CaptureResult.SENSOR_EXPOSURE_TIME),
                    focusDiopters = fd,
                    afState = result.get(CaptureResult.CONTROL_AF_STATE),
                    aeState = result.get(CaptureResult.CONTROL_AE_STATE)
                )
                main.post { listener.onLiveInfo(info) }
            }
        }
    }

    private fun updateRepeatingRequest() {
        val s = session ?: return
        val surf = previewSurface ?: return
        if (device == null) return
        try {
            val b = buildRequest(CameraDevice.TEMPLATE_PREVIEW, listOf(surf))
            s.setRepeatingRequest(b.build(), previewCallback, handler)
        } catch (t: Throwable) {
            Log.w(TAG, "setRepeatingRequest failed: ${t.message}")
        }
    }

    /** Tap-to-focus + tap-to-meter at normalized view coordinates (0..1). */
    fun focusAt(nx: Float, ny: Float) {
        handler.post {
            val s = session ?: return@post
            val dev = device ?: return@post
            val surf = previewSurface ?: return@post
            val chars = characteristics ?: return@post
            val caps = currentCaps ?: return@post
            val m = manual
            if (m.iso != null || m.exposureNs != null || m.focusDistance != null || m.afLocked) {
                main.post { listener.onNotice("Manual exposure/focus is active") }
                return@post
            }
            if (!caps.afModes.contains(CameraMetadata.CONTROL_AF_MODE_AUTO)) {
                main.post { listener.onNotice("Fixed-focus camera") }
                return@post
            }
            val active = chars.get(CameraCharacteristics.SENSOR_INFO_ACTIVE_ARRAY_SIZE) ?: return@post
            try {
                val x = (active.left + nx.coerceIn(0f, 1f) * active.width()).toInt().coerceIn(active.left, active.right)
                val y = (active.top + ny.coerceIn(0f, 1f) * active.height()).toInt().coerceIn(active.top, active.bottom)
                val size = (min(active.width(), active.height()) * 0.14f).toInt().coerceAtLeast(64)
                val rect = MeteringRectangle(
                    (x - size / 2).coerceAtLeast(active.left),
                    (y - size / 2).coerceAtLeast(active.top),
                    size, size, MeteringRectangle.METERING_WEIGHT_MAX
                )
                val b = dev.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                b.addTarget(surf)
                b.set(CaptureRequest.CONTROL_MODE, CameraMetadata.CONTROL_MODE_AUTO)
                b.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_AUTO)
                b.set(CaptureRequest.CONTROL_AF_REGIONS, arrayOf(rect))
                b.set(CaptureRequest.CONTROL_AE_REGIONS, arrayOf(rect))
                b.set(CaptureRequest.CONTROL_AF_TRIGGER, CameraMetadata.CONTROL_AF_TRIGGER_START)
                b.set(CaptureRequest.CONTROL_AE_PRECAPTURE_TRIGGER, CameraMetadata.CONTROL_AE_PRECAPTURE_TRIGGER_START)
                b.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_ON)
                b.set(CaptureRequest.CONTROL_AWB_MODE, CameraMetadata.CONTROL_AWB_MODE_AUTO)
                applyCropRegion(b)
                s.capture(b.build(), previewCallback, handler)
                handler.postDelayed({ updateRepeatingRequest() }, 1500)
            } catch (t: Throwable) {
                Log.w(TAG, "focusAt failed: ${t.message}")
            }
        }
    }

    // ------------------------------------------------------------------
    // Capture: entrypoint
    // ------------------------------------------------------------------

    fun capture(plan: CapturePlan, presetXml: String, naturalPresetXml: String) {
        if (capturing) {
            main.post { listener.onNotice("Capture already in progress") }
            return
        }
        capturing = true
        captureStartMs = SystemClock.uptimeMillis()
        main.post { listener.onCaptureProgress(0.02f, "Preparing") }
        handler.post {
            val caps = currentCaps
            if (caps == null || device == null || session == null) {
                failCapture("Camera not ready")
                return@post
            }
            val isFront = facing == CameraCharacteristics.LENS_FACING_FRONT
            // Never allow a RAW reader on the front path: reopen as YUV if stale.
            if (isFront && captureReaderIsRaw) {
                Log.w(TAG, "front reader is RAW (stale) — reopening as YUV")
                main.post { listener.onNotice("Front camera stream reset") }
                openInternal(CameraCharacteristics.LENS_FACING_FRONT)
                failCapture("Camera not ready")
                return@post
            }
            // Front camera is strictly single-frame YUV_420_888: never RAW, never bursts.
            val useYuv = isFront || captureReaderFormat != ImageFormat.RAW_SENSOR || !useRawForRear
            if (isFront) {
                Log.i(TAG, "VCAM_FRAME front capture: single YUV_420_888 frame")
            }
            val job = CaptureJob(
                plan = plan.copy(frames = plan.frames.coerceIn(1, 30), zoom = plan.zoom.coerceIn(1f, 4f)),
                presetXml = if (isFront) naturalPresetXml else presetXml,
                quality = plan.jpegQuality.coerceIn(60, 100),
                isFront = isFront,
                useYuv = useYuv
            )
            pendingCaptureJob = job
            if (useYuv) {
                captureExecutor.execute { runYuvCapture(job) }
            } else {
                captureExecutor.execute { runRawCapture(job) }
            }
        }
    }

    private fun failCapture(message: String) {
        Log.w(TAG, "failCapture: $message")
        capturing = false
        pendingCaptureJob = null
        drainQueues()
        main.post {
            listener.onCaptureProgress(0f, "")
            listener.onCaptureFailed(message)
        }
    }

    // ------------------------------------------------------------------
    // Capture: rear RAW burst (streaming into the native engine)
    // ------------------------------------------------------------------

    private fun runRawCapture(job: CaptureJob) {
        val t0 = SystemClock.uptimeMillis()
        val caps = currentCaps
        if (caps == null) {
            failCapture("Camera not ready")
            return
        }
        // Wait briefly for a preview result so we have the current CCM.
        var waited = 0
        while (lastResult == null && waited < 30) {
            Thread.sleep(20)
            waited++
        }
        val ccmTransform = lastResult?.get(CaptureResult.COLOR_CORRECTION_TRANSFORM)
        val ccm = if (ccmTransform != null) {
            // ColorSpaceTransform is row-major: element(column, row) -> row * 3 + column
            val arr = FloatArray(9)
            for (row in 0..2) for (col in 0..2) arr[row * 3 + col] = ccmTransform.getElement(col, row).toFloat()
            arr
        } else floatArrayOf(1f, 0f, 0f, 0f, 1f, 0f, 0f, 0f, 1f)
        val bracket = job.plan.bracket && manual.iso == null && manual.exposureNs == null
        var handle = 0L
        try {
            handle = NativeEngine.nativeBurstCreate(
                caps.rawWidth, caps.rawHeight, caps.cfaIndex, caps.blackLevel, caps.whiteLevel,
                if (ccm.size >= 9) ccm.copyOf(9) else floatArrayOf(1f, 0f, 0f, 0f, 1f, 0f, 0f, 0f, 1f),
                job.presetXml, lutDirProvider(), bracket, job.plan.zoom
            )
            if (handle == 0L) throw IOException("native session create failed")
        } catch (t: Throwable) {
            fallbackRawToYuv(job, t.message ?: "native init failed")
            return
        }
        var handleOwned = true
        try {
            resultsByTs.clear()
            drainQueues()
            var sent = 0
            val total = job.plan.frames
            var acceptedCount = 0
            while (sent < total) {
                val batch = min(BATCH, total - sent)
                val baseIso = lastResult?.get(CaptureResult.SENSOR_SENSITIVITY) ?: 200
                val baseExp = lastResult?.get(CaptureResult.SENSOR_EXPOSURE_TIME) ?: 10_000_000L
                val ok = submitRawBatch(batch, bracket, baseIso, baseExp)
                if (!ok) throw IOException("captureBurst submit failed")
                for (k in 0 until batch) {
                    val img = rawQueue.poll(8, TimeUnit.SECONDS) ?: throw IOException("RAW frame timeout")
                    try {
                        val res = awaitResult(img.timestamp, 2000)
                        val bytes = rawImageToBytes(img, caps.rawWidth, caps.rawHeight)
                        val meta = extractMeta(res)
                        val status = NativeEngine.nativeBurstAddFrame(
                            handle, bytes, meta.iso, meta.exposureNs, meta.wbR, 1f, meta.wbB
                        )
                        if (status == 1) acceptedCount++
                    } finally {
                        runCatching { img.close() }
                    }
                    sent++
                    val progress = 0.06f + 0.70f * sent.toFloat() / total.toFloat()
                    val label = if (sent == 1) "RAW reference locked" else "Merging RAW ${acceptedCount}/${min(sent, total)}"
                    main.post { listener.onCaptureProgress(progress, label) }
                }
            }
            if (acceptedCount == 0) throw IOException("no usable frames")
            main.post { listener.onCaptureProgress(0.82f, "Fusing burst • colour science") }
            handleOwned = false // finish() consumes the handle even on error
            val outBytes = NativeEngine.nativeBurstFinish(handle, job.plan.format, job.quality, displayRotationTurns())
            val totalMs = SystemClock.uptimeMillis() - t0
            Log.i(TAG, "VCAM_TIMING stage=raw total_ms=$totalMs accepted=$acceptedCount")
            completeCapture(outBytes, job.plan.format)
        } catch (t: Throwable) {
            Log.w(TAG, "RAW capture failed: ${t.message}")
            if (handleOwned && handle != 0L) runCatching { NativeEngine.nativeBurstDestroy(handle) }
            resultsByTs.clear()
            drainQueues()
            if (t.message?.contains("timeout", ignoreCase = true) == true || t.message?.contains("captureBurst", ignoreCase = true) == true || t.message?.contains("no usable", ignoreCase = true) == true) {
                fallbackRawToYuv(job, t.message ?: "RAW failure")
            } else {
                failCapture("Capture failed: ${t.message ?: "unknown error"}")
            }
        }
    }

    private fun submitRawBatch(count: Int, bracket: Boolean, baseIso: Int, baseExp: Long): Boolean {
        val latch = CountDownLatch(1)
        val ok = AtomicBoolean(false)
        handler.post {
            try {
                val s = session ?: throw IllegalStateException("session closed")
                val dev = device ?: throw IllegalStateException("device closed")
                val targets = listOfNotNull(previewSurface, captureReader?.surface)
                if (captureReader == null) throw IllegalStateException("reader closed")
                val requests = ArrayList<CaptureRequest>(count)
                val manualExp = manual.iso != null || manual.exposureNs != null
                for (i in 0 until count) {
                    val b = buildRequest(CameraDevice.TEMPLATE_STILL_CAPTURE, targets)
                    b.set(CaptureRequest.CONTROL_AWB_LOCK, true)
                    if (!bracket && !manualExp) {
                        // Freeze AE across the burst so every RAW frame shares one exposure
                        // (consistent temporal statistics, no accidental exposure fusion).
                        b.set(CaptureRequest.CONTROL_AE_LOCK, true)
                    }
                    if (bracket) {
                        val ev = when {
                            i == 0 -> 0.0
                            i % 2 == 1 -> -2.0
                            else -> 2.0
                        }
                        val caps = currentCaps
                        val exp = (baseExp * 2.0.pow(ev)).toLong()
                            .coerceIn(caps?.exposureMinNs ?: 100_000L, caps?.exposureMaxNs ?: 1_000_000_000L)
                        b.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_OFF)
                        b.set(CaptureRequest.SENSOR_EXPOSURE_TIME, exp)
                        b.set(CaptureRequest.SENSOR_SENSITIVITY, baseIso.coerceIn(caps?.isoMin ?: 100, caps?.isoMax ?: 3200))
                        b.set(CaptureRequest.SENSOR_FRAME_DURATION, max(exp + 8_000_000L, 33_333_333L))
                    }
                    requests.add(b.build())
                }
                s.captureBurst(requests, object : CameraCaptureSession.CaptureCallback() {
                    override fun onCaptureCompleted(session: CameraCaptureSession, request: CaptureRequest, result: TotalCaptureResult) {
                        val ts = result.get(CaptureResult.SENSOR_TIMESTAMP) ?: 0L
                        resultsByTs[ts] = result
                    }

                    override fun onCaptureFailed(session: CameraCaptureSession, request: CaptureRequest, failure: android.hardware.camera2.CaptureFailure) {
                        Log.w(TAG, "captureBurst frame failed: reason=${failure.reason}")
                    }
                }, handler)
                ok.set(true)
            } catch (t: Throwable) {
                Log.w(TAG, "submitRawBatch failed: ${t.message}")
                ok.set(false)
            } finally {
                latch.countDown()
            }
        }
        latch.await(3, TimeUnit.SECONDS)
        return ok.get()
    }

    private fun awaitResult(timestamp: Long, timeoutMs: Long): TotalCaptureResult? {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (SystemClock.uptimeMillis() < deadline) {
            resultsByTs.remove(timestamp)?.let { return it }
            if (timestamp == 0L) {
                val any = resultsByTs.entries.firstOrNull()
                if (any != null) {
                    resultsByTs.remove(any.key)
                    return any.value
                }
            }
            Thread.sleep(15)
        }
        return resultsByTs.remove(timestamp) ?: resultsByTs.entries.firstOrNull()?.let {
            resultsByTs.remove(it.key)
            it.value
        }
    }

    /** Quarter turns clockwise required to make the sensor image upright. */
    private fun displayRotationTurns(): Int = (((currentCaps?.sensorOrientation ?: 90) / 90) % 4)

    private fun extractMeta(res: TotalCaptureResult?): FrameMeta {
        val iso = (res?.get(CaptureResult.SENSOR_SENSITIVITY) ?: 100).toFloat()
        val exp = res?.get(CaptureResult.SENSOR_EXPOSURE_TIME) ?: 10_000_000L
        val gains = res?.get(CaptureResult.COLOR_CORRECTION_GAINS)
        val wbR = if (gains != null && gains.greenEven > 0.01f) (gains.red / gains.greenEven).coerceIn(0.25f, 4f) else 1f
        val wbB = if (gains != null && gains.greenOdd > 0.01f) (gains.blue / gains.greenOdd).coerceIn(0.25f, 4f) else 1f
        return FrameMeta(iso, exp, wbR, wbB)
    }

    private fun rawImageToBytes(image: Image, width: Int, height: Int): ByteArray {
        val plane = image.planes[0]
        val buf = plane.buffer
        val rowStride = plane.rowStride
        val rowBytes = width * 2
        val out = ByteArray(rowBytes * height)
        if (rowStride == rowBytes) {
            buf.rewind()
            buf.get(out, 0, min(out.size, buf.remaining()))
            return out
        }
        // Padded rows: copy row by row using absolute reads (robust against row padding).
        for (r in 0 until height) {
            val base = r * rowStride
            if (base + rowBytes > buf.limit()) break
            var i = 0
            while (i < rowBytes) {
                out[r * rowBytes + i] = buf.get(base + i)
                i++
            }
        }
        return out
    }

    // ------------------------------------------------------------------
    // Capture: YUV_420_888 single frame (front camera + rear fallback)
    // ------------------------------------------------------------------

    private fun runYuvCapture(job: CaptureJob) {
        val t0 = SystemClock.uptimeMillis()
        try {
            drainQueues()
            resultsByTs.clear()
            val latch = CountDownLatch(1)
            val ok = AtomicBoolean(false)
            handler.post {
                try {
                    val s = session ?: throw IllegalStateException("session closed")
                    val reader = captureReader ?: throw IllegalStateException("reader closed")
                    val dev = device ?: throw IllegalStateException("device closed")
                    val targets = listOfNotNull(previewSurface, reader.surface)
                    val b = buildRequest(CameraDevice.TEMPLATE_STILL_CAPTURE, targets)
                    b.set(CaptureRequest.CONTROL_AWB_LOCK, true)
                    s.capture(b.build(), object : CameraCaptureSession.CaptureCallback() {
                        override fun onCaptureCompleted(session: CameraCaptureSession, request: CaptureRequest, result: TotalCaptureResult) {
                            val ts = result.get(CaptureResult.SENSOR_TIMESTAMP) ?: 0L
                            resultsByTs[ts] = result
                        }
                    }, handler)
                    ok.set(true)
                } catch (t: Throwable) {
                    Log.w(TAG, "YUV capture submit failed: ${t.message}")
                    ok.set(false)
                } finally {
                    latch.countDown()
                }
            }
            latch.await(3, TimeUnit.SECONDS)
            if (!ok.get()) throw IOException("YUV capture submit failed")
            val img = yuvQueue.poll(8, TimeUnit.SECONDS) ?: throw IOException("YUV frame timeout")
            try {
                if (img.format != ImageFormat.YUV_420_888) throw IOException("unexpected format ${img.format}, expected YUV_420_888")
                val res = awaitResult(img.timestamp, 1500)
                if (res == null) {
                    // metadata is optional for the safe path
                }
                val w = img.width
                val h = img.height
                val planes = img.planes
                if (planes.size < 3) throw IOException("unexpected YUV planes")
                val y = densePlane(planes[0], w, h, 1, 1)
                val uw = (w + 1) / 2
                val uh = (h + 1) / 2
                val u = densePlane(planes[1], uw, uh, 2, 2)
                val v = densePlane(planes[2], uw, uh, 2, 2)
                main.post { listener.onCaptureProgress(0.55f, "Processing YUV frame") }
                val outBytes = NativeEngine.nativeProcessFrontYuv(y, u, v, w, h, w, job.presetXml, lutDirProvider(), job.quality, displayRotationTurns())
                val total = SystemClock.uptimeMillis() - t0
                Log.i(TAG, "VCAM_FRAME status=FrontYuv w=$w h=$h")
                Log.i(TAG, "VCAM_TIMING stage=front total_ms=$total")
                completeCapture(outBytes, "jpeg")
            } finally {
                runCatching { img.close() }
            }
        } catch (t: Throwable) {
            Log.w(TAG, "YUV capture failed: ${t.message}")
            failCapture("Capture failed: ${t.message ?: "unknown error"}")
        }
    }

    /**
     * Copy an image plane into a densely packed W x H byte array.
     * [sx], [sy] are the max row / column subsampling factors (2 for chroma).
     */
    private fun densePlane(plane: Image.Plane, w: Int, h: Int, sx: Int, sy: Int): ByteArray {
        val buf = plane.buffer
        val rowStride = plane.rowStride
        val pixStride = plane.pixelStride
        val out = ByteArray(w * h)
        for (r in 0 until h) {
            val rowBase = r * rowStride
            for (c in 0 until w) {
                val idx = rowBase + c * pixStride
                out[r * w + c] = if (idx < buf.limit()) buf.get(idx) else 0
            }
        }
        return out
    }

    private fun fallbackRawToYuv(job: CaptureJob, reason: String) {
        Log.w(TAG, "falling back to YUV capture: $reason")
        drainQueues()
        main.post { listener.onNotice("RAW burst unavailable — using YUV fallback") }
        useRawForRear = false
        pendingFallbackJob = job.copy(useYuv = true, plan = job.plan.copy(bracket = false))
        handler.post {
            openInternal(CameraCharacteristics.LENS_FACING_BACK)
        }
    }

    // ------------------------------------------------------------------
    // Video recording (lean 1080p H.264 MP4 via MediaRecorder)
    // ------------------------------------------------------------------

    val recording: Boolean get() = isRecording

    fun startRecording(onResult: (Boolean, String?) -> Unit) {
        if (isRecording || pendingVideoStart) {
            main.post { onResult(false, "Already recording") }
            return
        }
        if (capturing) {
            main.post { onResult(false, "Capture in progress") }
            return
        }
        handler.post {
            if (previewSurface == null) {
                main.post { onResult(false, "Preview not ready") }
                return@post
            }
            pendingVideoStart = true
            openInternal(facing)
            // The result is delivered asynchronously through videoResultCallback.
            videoResultCallback = onResult
        }
    }

    @Volatile private var videoResultCallback: ((Boolean, String?) -> Unit)? = null
    @Volatile private var videoStopCallback: ((String?, String?) -> Unit)? = null

    private fun createVideoSession(camera: CameraDevice, gen: Int, surf: Surface, caps: DeviceCaps) {
        val resolver = context.contentResolver
        try {
            val name = "VCAM_VIDEO_${System.currentTimeMillis()}.mp4"
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.MIME_TYPE, "video/mp4")
                put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_MOVIES}/vcam")
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val collection = MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            val uri = resolver.insert(collection, values) ?: throw IOException("MediaStore insert failed")
            val pfd = resolver.openFileDescriptor(uri, "w") ?: throw IOException("cannot open output")
            @Suppress("DEPRECATION")
            val rec = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) MediaRecorder(context) else MediaRecorder()
            rec.setVideoSource(MediaRecorder.VideoSource.SURFACE)
            rec.setAudioSource(MediaRecorder.AudioSource.CAMCORDER)
            rec.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
            rec.setOutputFile(pfd.fileDescriptor)
            rec.setVideoEncodingBitRate(20_000_000)
            rec.setVideoFrameRate(30)
            rec.setVideoSize(1920, 1080)
            rec.setVideoEncoder(MediaRecorder.VideoEncoder.H264)
            rec.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
            rec.setAudioEncodingBitRate(128_000)
            rec.setAudioSamplingRate(44_100)
            rec.setOrientationHint(caps.sensorOrientation)
            rec.prepare()
            recorder = rec
            videoPfd = pfd
            videoUri = uri
            val surfaces = listOf(surf, rec.surface)
            val callback = object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(s: CameraCaptureSession) {
                    if (gen != deviceGen || device == null) {
                        runCatching { s.close() }
                        cleanupVideo(deleteUri = true)
                        pendingVideoStart = false
                        return
                    }
                    try {
                        session = s
                        val b = buildRequest(CameraDevice.TEMPLATE_RECORD, surfaces)
                        s.setRepeatingRequest(b.build(), previewCallback, handler)
                        rec.start()
                        isRecording = true
                        recordingStartMs = SystemClock.uptimeMillis()
                        main.post { videoResultCallback?.invoke(true, null); videoResultCallback = null }
                    } catch (t: Throwable) {
                        Log.w(TAG, "start recorder failed: ${t.message}")
                        cleanupVideo(deleteUri = true)
                        pendingVideoStart = false
                        main.post { videoResultCallback?.invoke(false, t.message); videoResultCallback = null }
                        openInternal(facing)
                    }
                }

                override fun onConfigureFailed(s: CameraCaptureSession) {
                    if (gen != deviceGen) return
                    cleanupVideo(deleteUri = true)
                    pendingVideoStart = false
                    main.post { videoResultCallback?.invoke(false, "Recorder session failed"); videoResultCallback = null }
                    openInternal(facing)
                }
            }
            camera.createCaptureSession(SessionConfiguration(
                SessionConfiguration.SESSION_REGULAR,
                surfaces.map { OutputConfiguration(it) },
                { r -> handler.post(r) },
                callback
            ))
        } catch (t: Throwable) {
            Log.w(TAG, "video session failed: ${t.message}")
            cleanupVideo(deleteUri = true)
            pendingVideoStart = false
            main.post { videoResultCallback?.invoke(false, t.message ?: "video failed"); videoResultCallback = null }
            openInternal(facing)
        }
    }

    private fun cleanupVideo(deleteUri: Boolean) {
        runCatching { recorder?.reset() }
        runCatching { recorder?.release() }
        recorder = null
        runCatching { videoPfd?.close() }
        videoPfd = null
        val uri = videoUri
        videoUri = null
        if (deleteUri && uri != null) {
            runCatching { context.contentResolver.delete(uri, null, null) }
        }
        isRecording = false
    }

    fun stopRecording(onResult: (String?, String?) -> Unit) {
        handler.post {
            if (!isRecording) {
                main.post { onResult(null, "Not recording") }
                return@post
            }
            val uri = videoUri
            try {
                runCatching { session?.stopRepeating() }
                runCatching { session?.abortCaptures() }
                runCatching { recorder?.stop() }
                runCatching { recorder?.reset() }
                runCatching { recorder?.release() }
                recorder = null
                runCatching { videoPfd?.close() }
                videoPfd = null
                if (uri != null) {
                    val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                    runCatching { context.contentResolver.update(uri, done, null, null) }
                }
                videoUri = null
                isRecording = false
                pendingVideoStart = false
                val local = File(context.filesDir, "captures/VCAM_VIDEO_${System.currentTimeMillis()}.mp4")
                main.post { onResult(uri?.toString(), null) }
            } catch (t: Throwable) {
                Log.w(TAG, "stop recorder failed: ${t.message}")
                cleanupVideo(deleteUri = false)
                pendingVideoStart = false
                main.post { onResult(null, t.message ?: "stop failed") }
            } finally {
                openInternal(facing)
            }
        }
    }

    // ------------------------------------------------------------------
    // Saving
    // ------------------------------------------------------------------

    private fun completeCapture(bytes: ByteArray, format: String) {
        try {
            main.post { listener.onCaptureProgress(0.92f, "Saving") }
            val saved = MediaStoreSaver.save(context, bytes, format)
            val total = SystemClock.uptimeMillis() - captureStartMs
            Log.i(TAG, "VCAM_RESULT format=$format bytes=${bytes.size} totalMs=$total")
            capturing = false
            pendingCaptureJob = null
            main.post {
                listener.onCaptureProgress(0f, "")
                listener.onCaptureComplete(CaptureOutcome(saved.uri, saved.localFile.absolutePath, saved.displayName, format, total))
            }
        } catch (t: Throwable) {
            Log.w(TAG, "save failed: ${t.message}")
            failCapture("Saving failed: ${t.message ?: "unknown error"}")
        }
    }
}
