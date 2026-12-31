package com.dwip.vcam.ui

import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.FileDownload
import androidx.compose.material.icons.rounded.PhotoLibrary
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.dwip.vcam.VcamState
import com.dwip.vcam.data.HslShift
import com.dwip.vcam.data.Preset
import com.dwip.vcam.engine.NativeEngine
import com.dwip.vcam.ui.components.LabeledSliderRow
import com.dwip.vcam.ui.theme.VcamLavender
import com.dwip.vcam.ui.theme.VcamMuted
import com.dwip.vcam.ui.theme.VcamSurfaceHigh
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.Executors
import kotlin.math.roundToInt

/**
 * Serialises every native preview call (create / grade / destroy) on one
 * background thread so a handle can never be destroyed while it is grading.
 */
private class StudioPreviewEngine(private val lutDir: String) {
    private val exec = Executors.newSingleThreadExecutor { r -> Thread(r, "vcam-studio").apply { isDaemon = true } }
    private val main = Handler(Looper.getMainLooper())
    private var handle = 0L
    @Volatile private var gradeGen = 0L

    fun setImage(bytes: ByteArray?, onDone: (Boolean) -> Unit) {
        gradeGen++
        exec.execute {
            if (handle != 0L) {
                runCatching { NativeEngine.nativePreviewDestroy(handle) }
                handle = 0L
            }
            var ok = false
            if (bytes != null) {
                val h = runCatching { NativeEngine.nativePreviewCreate(bytes, 1280) }.getOrDefault(0L)
                handle = h
                ok = h != 0L
            }
            main.post { onDone(ok) }
        }
    }

    fun grade(xml: String, quality: Int, onDone: (ByteArray?) -> Unit) {
        val g = ++gradeGen
        exec.execute {
            val h = handle
            val out = if (h != 0L && g == gradeGen) runCatching { NativeEngine.nativePreviewGrade(h, xml, lutDir, quality) }.getOrNull() else null
            if (g == gradeGen) main.post { onDone(out) }
        }
    }

    fun close() {
        gradeGen++
        exec.execute {
            if (handle != 0L) runCatching { NativeEngine.nativePreviewDestroy(handle) }
            handle = 0L
        }
        exec.shutdown()
    }
}

@Composable
fun PresetStudioScreen(state: VcamState, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var working by remember { mutableStateOf(state.activePreset.clamped()) }
    var imageBytes by remember { mutableStateOf<ByteArray?>(state.studioSeedImage) }
    var beforeBitmap by remember { mutableStateOf<ImageBitmap?>(null) }
    var afterBitmap by remember { mutableStateOf<ImageBitmap?>(null) }
    var compare by remember { mutableStateOf(false) }
    var processing by remember { mutableStateOf(false) }
    var category by remember { mutableIntStateOf(0) }
    var imageInfo by remember { mutableStateOf("") }

    val engine = remember { StudioPreviewEngine(state.lutDir) }
    DisposableEffect(Unit) {
        onDispose { engine.close() }
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            scope.launch {
                val bytes = withContext(Dispatchers.IO) {
                    runCatching { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull()
                }
                if (bytes != null) imageBytes = bytes
            }
        }
    }

    // Default test photo: the last capture, or the bundled mockup scene.
    LaunchedEffect(Unit) {
        if (imageBytes == null) {
            val last = state.latestCapture
            val bytes = if (last != null && (last.name.endsWith(".jpg") || last.name.endsWith(".png"))) {
                withContext(Dispatchers.IO) { runCatching { last.readBytes() }.getOrNull() }
            } else null
            imageBytes = bytes ?: withContext(Dispatchers.IO) {
                runCatching { context.assets.open("sample/sample.png").use { it.readBytes() } }.getOrNull()
            }
            if (last != null && bytes != null) imageInfo = "Last capture"
        }
    }

    // Load a new photo into the native preview session.
    LaunchedEffect(imageBytes) {
        val bytes = imageBytes
        if (bytes == null) return@LaunchedEffect
        processing = true
        afterBitmap = null
        val bmp = withContext(Dispatchers.Default) { decodeSampled(bytes, 1280)?.asImageBitmap() }
        beforeBitmap = bmp
        engine.setImage(bytes) { ok ->
            if (!ok) state.toast("Could not decode that photo")
            processing = false
        }
    }

    // Debounced live grading with the exact same Rust pipeline as real captures.
    LaunchedEffect(working, imageBytes) {
        if (imageBytes == null) return@LaunchedEffect
        processing = true
        delay(70)
        val xml = working.toXml()
        engine.grade(xml, 88) { bytes ->
            if (bytes != null) {
                val bmp = runCatching { BitmapFactory.decodeByteArray(bytes, 0, bytes.size) }.getOrNull()
                if (bmp != null) afterBitmap = bmp.asImageBitmap()
            }
            processing = false
        }
    }

    fun export() {
        val base = working.clamped()
        val saved = if (state.repo.isBuiltin(base.id)) {
            state.repo.save(base.copy(id = "custom_${base.id}", name = "${base.name} Custom"), activate = true)
        } else {
            state.repo.save(base, activate = true)
        }
        state.refreshPresets()
        state.applyPreset(saved)
        state.toast("Exported XML · '${saved.name}' is now active")
        onBack()
    }

    Column(Modifier.fillMaxSize().background(Color.Black).statusBarsPadding().navigationBarsPadding()) {
        // ---- top bar ----
        Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back", tint = Color.White) }
            Column(Modifier.weight(1f)) {
                Text("Preset Studio", style = MaterialTheme.typography.titleLarge, color = Color.White)
                Text(
                    "${working.name} · ${working.id}" + if (imageInfo.isNotEmpty()) " · $imageInfo" else "",
                    style = MaterialTheme.typography.bodySmall, color = VcamMuted, maxLines = 1, overflow = TextOverflow.Ellipsis
                )
            }
            Button(
                onClick = { export() },
                colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary, contentColor = MaterialTheme.colorScheme.onPrimary),
                modifier = Modifier.padding(end = 8.dp)
            ) {
                Icon(Icons.Rounded.FileDownload, null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text("Export XML")
            }
        }

        // ---- image with press-and-hold Before/After ----
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .padding(horizontal = 10.dp, vertical = 4.dp)
                .clip(RoundedCornerShape(22.dp))
                .background(Color(0xFF0B0B0E))
                .pointerInput(Unit) {
                    detectTapGestures(onPress = {
                        compare = true
                        try {
                            tryAwaitRelease()
                        } finally {
                            compare = false
                        }
                    })
                }
        ) {
            val shown = if (compare) (beforeBitmap ?: afterBitmap) else (afterBitmap ?: beforeBitmap)
            if (shown != null) {
                Image(shown, contentDescription = "Studio preview", contentScale = ContentScale.Fit, modifier = Modifier.fillMaxSize())
            } else {
                Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
                    Icon(Icons.Rounded.PhotoLibrary, null, tint = VcamMuted, modifier = Modifier.size(36.dp))
                    Spacer(Modifier.height(8.dp))
                    Text("Pick a test photo to begin", color = VcamMuted, style = MaterialTheme.typography.bodyMedium)
                }
            }
            Text(
                if (compare) "BEFORE" else "AFTER",
                color = Color.White,
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.align(Alignment.TopStart).padding(10.dp)
                    .clip(RoundedCornerShape(50)).background(Color.Black.copy(alpha = 0.6f)).padding(horizontal = 10.dp, vertical = 5.dp)
            )
            if (processing) {
                LinearProgressIndicator(Modifier.fillMaxWidth().height(2.dp).align(Alignment.TopCenter))
            }
            Text(
                "Hold image to compare with original",
                color = Color.White.copy(alpha = 0.85f),
                style = MaterialTheme.typography.labelSmall,
                modifier = Modifier.align(Alignment.BottomCenter).padding(8.dp)
                    .clip(RoundedCornerShape(50)).background(Color.Black.copy(alpha = 0.55f)).padding(horizontal = 10.dp, vertical = 4.dp)
            )
        }

        // ---- photo source row ----
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            FilterChip(
                selected = false,
                onClick = { picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
                label = { Text("Pick photo") },
                leadingIcon = { Icon(Icons.Rounded.PhotoLibrary, null, modifier = Modifier.size(16.dp)) }
            )
            FilterChip(
                selected = imageInfo == "Last capture",
                onClick = {
                    val last = state.latestCapture
                    if (last != null && (last.name.endsWith(".jpg") || last.name.endsWith(".png"))) {
                        scope.launch {
                            val bytes = withContext(Dispatchers.IO) { runCatching { last.readBytes() }.getOrNull() }
                            if (bytes != null) {
                                imageInfo = "Last capture"
                                imageBytes = bytes
                            } else state.toast("No JPEG/PNG capture yet")
                        }
                    } else state.toast("No JPEG/PNG capture yet")
                },
                label = { Text("Last capture") }
            )
            FilterChip(
                selected = imageInfo == "Sample scene",
                onClick = {
                    scope.launch {
                        val bytes = withContext(Dispatchers.IO) {
                            runCatching { context.assets.open("sample/sample.png").use { it.readBytes() } }.getOrNull()
                        }
                        if (bytes != null) {
                            imageInfo = "Sample scene"
                            imageBytes = bytes
                        }
                    }
                },
                label = { Text("Sample scene") }
            )
        }

        // ---- category tabs ----
        val categories = listOf("Light", "Color", "Detail", "Look")
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            categories.forEachIndexed { index, label ->
                val selected = category == index
                Box(
                    Modifier
                        .clip(RoundedCornerShape(50))
                        .background(if (selected) MaterialTheme.colorScheme.secondaryContainer else VcamSurfaceHigh)
                        .clickable { category = index }
                        .padding(horizontal = 16.dp, vertical = 8.dp)
                ) {
                    Text(
                        label,
                        color = if (selected) MaterialTheme.colorScheme.onSecondaryContainer else Color.White,
                        style = MaterialTheme.typography.labelLarge
                    )
                }
            }
            // quick preset-style switch: start from current active vs factory
            Box(
                Modifier
                    .clip(RoundedCornerShape(50))
                    .border(1.dp, MaterialTheme.colorScheme.outline, RoundedCornerShape(50))
                    .clickable { working = state.activePreset.clamped() }
                    .padding(horizontal = 14.dp, vertical = 8.dp)
            ) {
                Text("Reset", color = VcamMuted, style = MaterialTheme.typography.labelMedium)
            }
        }

        // ---- sliders ----
        LazyColumn(Modifier.fillMaxWidth().height(232.dp).padding(horizontal = 16.dp)) {
            when (category) {
                0 -> {
                    item { LabeledSliderRow("Exposure", Preset.f(working.exposureEv) + " EV", working.exposureEv, -2f..2f) { v -> working = working.copy(exposureEv = v) } }
                    item { LabeledSliderRow("Contrast", Preset.f(working.contrast), working.contrast, -1f..1f) { v -> working = working.copy(contrast = v) } }
                    item { LabeledSliderRow("Highlights", Preset.f(working.highlights), working.highlights, -1f..1f) { v -> working = working.copy(highlights = v) } }
                    item { LabeledSliderRow("Shadows", Preset.f(working.shadows), working.shadows, -1f..1f) { v -> working = working.copy(shadows = v) } }
                    item { LabeledSliderRow("Blacks", Preset.f(working.blacks), working.blacks, -1f..1f) { v -> working = working.copy(blacks = v) } }
                    item { LabeledSliderRow("Whites", Preset.f(working.whites), working.whites, -1f..1f) { v -> working = working.copy(whites = v) } }
                    item { LabeledSliderRow("Vibrance", Preset.f(working.vibrance), working.vibrance, -1f..1f) { v -> working = working.copy(vibrance = v) } }
                    item { LabeledSliderRow("Saturation", Preset.f(working.saturation), working.saturation, -1f..1f) { v -> working = working.copy(saturation = v) } }
                }
                1 -> {
                    item {
                        LabeledSliderRow("Sky / Blue shift", Preset.f(working.hslBand("blue").hue), working.hslBand("blue").hue, -1f..1f) { v ->
                            working = working.withBand("blue", working.hslBand("blue").copy(hue = v))
                        }
                    }
                    item {
                        LabeledSliderRow("Sky saturation", Preset.f(working.hslBand("blue").sat), working.hslBand("blue").sat, -1f..1f) { v ->
                            working = working.withBand("blue", working.hslBand("blue").copy(sat = v))
                        }
                    }
                    item {
                        LabeledSliderRow("Aqua / Teal shift", Preset.f(working.hslBand("aqua").hue), working.hslBand("aqua").hue, -1f..1f) { v ->
                            working = working.withBand("aqua", working.hslBand("aqua").copy(hue = v))
                        }
                    }
                    item {
                        LabeledSliderRow("Green shift", Preset.f(working.hslBand("green").hue), working.hslBand("green").hue, -1f..1f) { v ->
                            working = working.withBand("green", working.hslBand("green").copy(hue = v))
                        }
                    }
                    item {
                        LabeledSliderRow("Green richness", Preset.f(working.hslBand("green").sat), working.hslBand("green").sat, -1f..1f) { v ->
                            working = working.withBand("green", working.hslBand("green").copy(sat = v))
                        }
                    }
                    item {
                        LabeledSliderRow("Warm / Orange sat", Preset.f(working.hslBand("orange").sat), working.hslBand("orange").sat, -1f..1f) { v ->
                            working = working.withBand("orange", working.hslBand("orange").copy(sat = v))
                        }
                    }
                    item {
                        LabeledSliderRow("Warm luminance", Preset.f(working.hslBand("orange").lum), working.hslBand("orange").lum, -1f..1f) { v ->
                            working = working.withBand("orange", working.hslBand("orange").copy(lum = v))
                        }
                    }
                    item { LabeledSliderRow("Temperature", Preset.f(working.temperature), working.temperature, -1f..1f) { v -> working = working.copy(temperature = v) } }
                    item { LabeledSliderRow("Tint", Preset.f(working.tint), working.tint, -1f..1f) { v -> working = working.copy(tint = v) } }
                }
                2 -> {
                    item { LabeledSliderRow("Detail (sharpen)", Preset.f(working.sharpen), working.sharpen, 0f..1f) { v -> working = working.copy(sharpen = v) } }
                    item { LabeledSliderRow("Clarity (local contrast)", Preset.f(working.clarity), working.clarity, 0f..1f) { v -> working = working.copy(clarity = v) } }
                    item { LabeledSliderRow("Denoise luma", Preset.f(working.denoiseLuma), working.denoiseLuma, 0f..1f) { v -> working = working.copy(denoiseLuma = v) } }
                    item { LabeledSliderRow("Denoise chroma", Preset.f(working.denoiseChroma), working.denoiseChroma, 0f..1f) { v -> working = working.copy(denoiseChroma = v) } }
                    item { LabeledSliderRow("Deghost tolerance", Preset.f(working.deghost), working.deghost, 0.2f..3f) { v -> working = working.copy(deghost = v) } }
                    item {
                        LabeledSliderRow("Burst frames (Normal)", "${working.burstFrames}", working.burstFrames.toFloat(), 1f..15f, steps = 13) { v ->
                            val n = v.roundToInt()
                            working = working.copy(burstFrames = n, maxDetailFrames = maxOf(working.maxDetailFrames, n))
                        }
                    }
                    item {
                        LabeledSliderRow("Burst frames (Max Detail)", "${working.maxDetailFrames}", working.maxDetailFrames.toFloat(), 3f..30f, steps = 26) { v ->
                            working = working.copy(maxDetailFrames = v.roundToInt())
                        }
                    }
                }
                else -> {
                    item { LabeledSliderRow("Halation", Preset.f(working.halation), working.halation, 0f..1f) { v -> working = working.copy(halation = v) } }
                    item { LabeledSliderRow("Halation threshold", Preset.f(working.halationThreshold), working.halationThreshold, 0.4f..1f) { v -> working = working.copy(halationThreshold = v) } }
                    item { LabeledSliderRow("Halation radius", "${working.halationRadius.roundToInt()}", working.halationRadius, 2f..64f) { v -> working = working.copy(halationRadius = v) } }
                    item { LabeledSliderRow("LUT strength", Preset.f(working.lutStrength), working.lutStrength, 0f..1f) { v -> working = working.copy(lutStrength = v) } }
                    item { LabeledSliderRow("JPEG quality", "${working.jpegQuality}", working.jpegQuality.toFloat(), 80f..100f, steps = 19) { v -> working = working.copy(jpegQuality = v.roundToInt()) } }
                    item {
                        Text("3D LUT (.cube)", style = MaterialTheme.typography.labelMedium, color = VcamMuted, modifier = Modifier.padding(top = 6.dp, bottom = 2.dp))
                        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            val options = listOf("none") + state.luts
                            options.forEach { name ->
                                FilterChip(
                                    selected = working.lutFile == name,
                                    onClick = {
                                        working = working.copy(
                                            lutFile = name,
                                            lutStrength = if (name == "none") 0f else maxOf(working.lutStrength, 0.35f)
                                        )
                                    },
                                    label = { Text(name.removeSuffix(".cube"), maxLines = 1) }
                                )
                            }
                        }
                    }
                    item {
                        Text(
                            "Tip: drop additional .cube files into the app's LUT folder or import them from the Presets sheet.",
                            style = MaterialTheme.typography.bodySmall, color = VcamMuted, modifier = Modifier.padding(vertical = 6.dp)
                        )
                    }
                }
            }
        }
    }
}
