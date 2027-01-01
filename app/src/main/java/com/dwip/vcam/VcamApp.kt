package com.dwip.vcam

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Color as AndroidColor
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.dwip.vcam.camera.Camera2Controller
import com.dwip.vcam.camera.CameraListener
import com.dwip.vcam.camera.CaptureOutcome
import com.dwip.vcam.camera.CapturePlan
import com.dwip.vcam.camera.DeviceCaps
import com.dwip.vcam.camera.LiveInfo
import com.dwip.vcam.camera.ManualControls
import com.dwip.vcam.data.MediaStoreSaver
import com.dwip.vcam.data.Preset
import com.dwip.vcam.data.XmlPresetRepository
import com.dwip.vcam.engine.NativeEngine
import com.dwip.vcam.ui.CameraScreen
import com.dwip.vcam.ui.DiagnosticsScreen
import com.dwip.vcam.ui.PresetStudioScreen
import com.dwip.vcam.ui.ViewerScreen
import com.dwip.vcam.ui.PermissionScreen
import com.dwip.vcam.ui.theme.VcamTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.io.File
import kotlin.math.max
import kotlin.math.roundToInt

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(AndroidColor.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(AndroidColor.BLACK)
        )
        setContent {
            VcamTheme {
                VcamRoot()
            }
        }
    }
}

enum class ShootingMode(val label: String) {
    NightSight("Night Sight"), Portrait("Portrait"), Camera("Camera"), Video("Video")
}

enum class QualityTier(val label: String) { Normal("Normal"), MaxDetail("Max Detail") }

enum class FlashChoice(val label: String) { Off("Off"), Auto("Auto"), On("On"), Torch("Torch") }

enum class AppScreen { Camera, Studio, Diagnostics, Viewer }

data class ToastEvent(val id: Long, val text: String)

class VcamState(context: Context) {
    val appContext: Context = context.applicationContext
    val repo = XmlPresetRepository(appContext)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    // library
    var presets by mutableStateOf(listOf<Preset>())
        private set
    var activePreset by mutableStateOf(Preset())
        private set
    var outputFormat by mutableStateOf("jpeg")
    var jpegQuality by mutableStateOf(97)
    var luts by mutableStateOf(listOf<String>())
        private set

    // camera
    var caps by mutableStateOf<DeviceCaps?>(null)
    var isFront by mutableStateOf(false)
    var sessionReady by mutableStateOf(false)
    var live by mutableStateOf(LiveInfo())
    var capturing by mutableStateOf(false)
    var progress by mutableStateOf(0f)
    var progressLabel by mutableStateOf("")
    var recording by mutableStateOf(false)
    var recordSeconds by mutableStateOf(0)

    // quick controls
    var mode by mutableStateOf(ShootingMode.Camera)
    var tier by mutableStateOf(QualityTier.Normal)
    var zoom by mutableStateOf(1f)
    var jw by mutableStateOf(true)
    var awbAuto by mutableStateOf(true)
    var evOpen by mutableStateOf(false)
    var exposureCompSteps by mutableStateOf(0)
    var afLocked by mutableStateOf(false)
    var macro by mutableStateOf(false)
    var flash by mutableStateOf(FlashChoice.Off)
    var timerSec by mutableStateOf(0)
    var timerCount by mutableStateOf(0)
    var bracketHdr by mutableStateOf(false)
    var horizonOn by mutableStateOf(true)
    var gridOn by mutableStateOf(false)
    var manualRailOpen by mutableStateOf(false)
    var manual by mutableStateOf(ManualControls())
    /** Debug override for preview transform calibration (0=none, 1=+90, 2=-90, 3=180). */
    var previewTransformMode by mutableStateOf(0)
    fun previewInfo(): String = controller.previewInfo()

    // navigation / results
    var screen by mutableStateOf(AppScreen.Camera)
    var latestCapture by mutableStateOf<File?>(null)
    var lastOutcome by mutableStateOf<CaptureOutcome?>(null)
    var lastEngineStats by mutableStateOf("{}")
    var studioSeedImage by mutableStateOf<ByteArray?>(null)
    var toastEvent by mutableStateOf<ToastEvent?>(null)
    private var toastId = 0L

    val lutDir: String get() = repo.lutDirPath()

    val controller: Camera2Controller = Camera2Controller(
        context = appContext,
        listener = object : CameraListener {
            override fun onCapsChanged(caps: DeviceCaps?) {
                this@VcamState.caps = caps
            }

            override fun onSessionReady(caps: DeviceCaps, isFront: Boolean) {
                this@VcamState.isFront = isFront
                sessionReady = true
            }

            override fun onSessionClosed() {
                sessionReady = false
            }

            override fun onLiveInfo(info: LiveInfo) {
                live = info
            }

            override fun onCaptureProgress(progress: Float, label: String) {
                this@VcamState.progress = progress
                progressLabel = label
                capturing = progress > 0f
            }

            override fun onCaptureComplete(outcome: CaptureOutcome) {
                capturing = false
                lastOutcome = outcome
                latestCapture = File(outcome.localPath)
                lastEngineStats = NativeEngine.safeLastStats()
                toast("Saved ${outcome.displayName} · ${"%.1f".format(outcome.totalMs / 1000f)}s")
            }

            override fun onCaptureFailed(message: String) {
                android.util.Log.w("vcam", "capture_failed: $message")
                capturing = false
                progress = 0f
                progressLabel = ""
                toast(message)
            }

            override fun onFrontFallback(message: String) {
                isFront = false
                toast(message)
            }

            override fun onNotice(message: String) {
                toast(message)
            }
        },
        lutDirProvider = { repo.lutDirPath() }
    )

    init {
        repo.seedFromAssets()
        refreshPresets()
        val act = repo.getActive()
        applyPreset(act, persist = false)
        latestCapture = MediaStoreSaver.latestCapture(appContext)
        lastEngineStats = NativeEngine.safeLastStats()
    }

    fun toast(message: String) {
        toastId++
        toastEvent = ToastEvent(toastId, message)
    }

    fun clearToast(id: Long) {
        if (toastEvent?.id == id) toastEvent = null
    }

    fun refreshPresets() {
        presets = repo.loadAll()
        luts = repo.listLuts()
    }

    fun applyPreset(preset: Preset, persist: Boolean = true) {
        val clean = preset.clamped()
        activePreset = clean
        jw = clean.jw
        awbAuto = clean.awb
        jpegQuality = clean.jpegQuality
        outputFormat = clean.outputFormat
        val step = caps?.aeStep ?: 0.1f
        exposureCompSteps = (clean.exposureBiasEv / step).roundToInt()
        if (persist) repo.setActive(clean.id)
        syncManual()
        syncFlash()
    }

    fun applyZoom(z: Float) {
        zoom = z.coerceIn(1f, 4f)
        controller.zoom = zoom
    }

    fun cycleZoom() {
        applyZoom(if (zoom < 1.5f) 2f else 1f)
    }

    fun toggleJw() {
        jw = !jw
    }

    fun toggleAwb() {
        awbAuto = !awbAuto
        syncManual()
    }

    fun toggleAfLock() {
        afLocked = !afLocked
        if (!afLocked) {
            // keep current lens position as manual focus? No: returning to AF releases the lock.
            manual = manual.copy(afLocked = false)
        } else {
            manual = manual.copy(afLocked = true, focusDistance = live.focusDiopters ?: manual.focusDistance)
        }
        syncManual()
    }

    fun toggleMacro() {
        macro = !macro
        syncManual()
    }

    fun setExposureComp(steps: Int) {
        exposureCompSteps = steps
        syncManual()
    }

    fun chooseFlash(choice: FlashChoice) {
        flash = choice
        syncFlash()
    }

    fun syncFlash() {
        controller.torchOn = flash == FlashChoice.Torch && caps?.hasFlash == true && !isFront
        controller.stillFlashMode = when (flash) {
            FlashChoice.Off, FlashChoice.Torch -> 0
            FlashChoice.Auto -> 1
            FlashChoice.On -> 2
        }
    }

    fun syncManual() {
        val step = caps?.aeStep ?: 0.1f
        manual = manual.copy(
            awbLock = !awbAuto,
            aeLock = manual.aeLock,
            afLocked = afLocked,
            macro = macro,
            exposureComp = exposureCompSteps
        )
        controller.manual = manual
    }

    fun updateManual(block: (ManualControls) -> ManualControls) {
        manual = block(manual)
        controller.manual = manual
    }

    /** Frames for the current tier / mode / preset. */
    fun plannedFrames(): Int {
        val p = activePreset
        val normal = p.burstFrames.coerceIn(1, 30)
        val detail = p.maxDetailFrames.coerceIn(1, 30)
        return when (mode) {
            ShootingMode.NightSight -> max(detail, normal + 2).coerceIn(2, 30)
            ShootingMode.Portrait -> max(normal, 5).coerceIn(1, 30)
            ShootingMode.Camera -> if (tier == QualityTier.MaxDetail) detail else normal
            ShootingMode.Video -> 1
        }
    }

    fun takePhoto() {
        if (capturing) return
        if (recording) return
        if (!sessionReady) {
            toast("Camera is still opening")
            return
        }
        if (timerSec > 0 && timerCount == 0) {
            scope.launch {
                for (i in timerSec downTo 1) {
                    timerCount = i
                    delay(1000)
                }
                timerCount = 0
                doCapture()
            }
        } else {
            doCapture()
        }
    }

    private fun doCapture() {
        if (!sessionReady) {
            toast("Camera is still opening")
            return
        }
        val p = activePreset.clamped().copy(
            jw = jw,
            awb = awbAuto,
            burstFrames = if (tier == QualityTier.Normal) activePreset.burstFrames.coerceIn(1, 30) else max(activePreset.burstFrames, 5),
            maxDetailFrames = if (tier == QualityTier.MaxDetail) activePreset.maxDetailFrames.coerceIn(1, 30) else activePreset.maxDetailFrames,
            outputFormat = outputFormat
        )
        val front = isFront
        val frames = if (front) 1 else plannedFrames()
        val natural = (presets.firstOrNull { it.id == "natural_clean" } ?: Preset()).let {
            val fmt = it.copy(denoiseLuma = minOf(it.denoiseLuma, 0.32f), jw = true, outputFormat = "jpeg")
            fmt.toXml()
        }
        val plan = CapturePlan(
            frames = frames,
            zoom = zoom,
            format = if (front) "jpeg" else outputFormat,
            jpegQuality = activePreset.jpegQuality.coerceIn(60, 100),
            bracket = bracketHdr && !front
        )
        val naturalXml = if (activePreset.front == "preset") p.toXml() else natural
        capturing = true
        progress = 0.02f
        progressLabel = "Preparing"
        controller.capture(plan, p.toXml(), naturalXml)
    }

    fun pressShutter() {
        if (mode == ShootingMode.Video) {
            if (recording) stopVideo() else startVideo()
        } else {
            takePhoto()
        }
    }

    private fun startVideo() {
        if (recording) return
        controller.startRecording { ok, msg ->
            recording = ok
            recordSeconds = 0
            if (!ok) toast(msg ?: "Could not start video")
        }
    }

    private fun stopVideo() {
        controller.stopRecording { uri, msg ->
            recording = false
            if (msg == null) {
                toast(if (uri != null) "Video saved to Movies/vcam" else "Video saved")
            } else {
                toast("Video error: $msg")
            }
            refreshPresets()
        }
    }

    fun tickRecording() {
        if (recording) recordSeconds++
    }

    fun openStudio(imageBytes: ByteArray? = null, preset: Preset = activePreset) {
        if (imageBytes != null) studioSeedImage = imageBytes
        screen = AppScreen.Studio
    }

    fun chooseOutputFormat(fmt: String) {
        outputFormat = fmt
    }

    fun onResumeCamera() {
        // Called when returning to the camera; the TextureView re-attaches automatically.
    }
}

@Composable
private fun VcamRoot() {
    val context = LocalContext.current
    val state = remember { VcamState(context) }
    val snackbarHost = remember { SnackbarHostState() }

    var hasCamera by remember {
        mutableStateOf(ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED)
    }
    val camPermLauncher = androidx.activity.compose.rememberLauncherForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.RequestPermission()
    ) { granted ->
        hasCamera = granted
        if (granted) state.controller.start()
    }

    LaunchedEffect(Unit) {
        if (!hasCamera) camPermLauncher.launch(Manifest.permission.CAMERA)
    }

    LaunchedEffect(state.toastEvent) {
        val ev = state.toastEvent ?: return@LaunchedEffect
        snackbarHost.currentSnackbarData?.dismiss()
        snackbarHost.showSnackbar(ev.text)
        state.clearToast(ev.id)
    }

    LaunchedEffect(state.recording) {
        if (state.recording) {
            state.recordSeconds = 0
            while (state.recording) {
                delay(1000)
                state.tickRecording()
            }
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            state.controller.release()
        }
    }

    Box(Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Color.Black)) {
        if (!hasCamera) {
            PermissionScreen(onRequest = { camPermLauncher.launch(Manifest.permission.CAMERA) })
        } else {
            when (state.screen) {
                AppScreen.Camera -> CameraScreen(state)
                AppScreen.Studio -> PresetStudioScreen(
                    state = state,
                    onBack = {
                        state.screen = AppScreen.Camera
                        state.refreshPresets()
                    }
                )
                AppScreen.Diagnostics -> DiagnosticsScreen(state, onBack = { state.screen = AppScreen.Camera })
                AppScreen.Viewer -> ViewerScreen(
                    state = state,
                    onBack = { state.screen = AppScreen.Camera },
                    onEditInStudio = { bytes ->
                        state.openStudio(bytes, state.activePreset)
                    }
                )
            }
        }
        SnackbarHost(
            hostState = snackbarHost,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(bottom = 150.dp)
        )
    }
}
