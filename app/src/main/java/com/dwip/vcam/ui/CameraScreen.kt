package com.dwip.vcam.ui

import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.view.TextureView
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowDropDown
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.CenterFocusWeak
import androidx.compose.material.icons.rounded.Exposure
import androidx.compose.material.icons.rounded.FlipCameraAndroid
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.LockOpen
import androidx.compose.material.icons.rounded.MoreHoriz
import androidx.compose.material.icons.rounded.NightsStay
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.PhotoCamera
import androidx.compose.material.icons.rounded.PhotoLibrary
import androidx.compose.material.icons.rounded.Palette
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material.icons.rounded.WbSunny
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.dwip.vcam.QualityTier
import com.dwip.vcam.ShootingMode
import com.dwip.vcam.VcamState
import com.dwip.vcam.ui.components.OverlayPill
import com.dwip.vcam.ui.components.ShutterButton
import com.dwip.vcam.ui.components.TonalCircleButton
import com.dwip.vcam.ui.components.formatEvSteps
import com.dwip.vcam.ui.components.formatExposure
import com.dwip.vcam.ui.components.formatFocus
import com.dwip.vcam.ui.theme.VcamBlack
import com.dwip.vcam.ui.theme.VcamDanger
import com.dwip.vcam.ui.theme.VcamLavender
import com.dwip.vcam.ui.theme.VcamMuted
import com.dwip.vcam.ui.theme.VcamOutline
import com.dwip.vcam.ui.theme.VcamSurfaceHigh
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.roundToInt

@Composable
fun CameraScreen(state: VcamState) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    var focusPoint by remember { mutableStateOf<Offset?>(null) }
    var focusSeq by remember { mutableIntStateOf(0) }
    // Bumped after attachPreview() sets controller.previewSize so the AndroidView
    // update lambda re-runs with the real buffer dimensions (not the 1920x1080 fallback).
    var previewGen by remember { mutableIntStateOf(0) }
    var showModeMenu by remember { mutableStateOf(false) }
    var showPresetSheet by remember { mutableStateOf(false) }
    var showQuickSheet by remember { mutableStateOf(false) }
    var showModesSheet by remember { mutableStateOf(false) }
    var thumb by remember { mutableStateOf<ImageBitmap?>(null) }
    val horizonAngle = rememberHorizonAngle(enabled = state.horizonOn && !state.isFront)

    LaunchedEffect(state.latestCapture) {
        val f = state.latestCapture
        thumb = if (f != null && (f.name.endsWith(".jpg") || f.name.endsWith(".png"))) {
            withContext(Dispatchers.IO) { decodeSampled(f, 256)?.asImageBitmap() }
        } else null
    }

    Box(Modifier.fillMaxSize().background(VcamBlack)) {
        Column(Modifier.fillMaxSize()) {
            // ------------------------- Viewfinder card -------------------------
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(start = 10.dp, end = 10.dp, top = 6.dp, bottom = 4.dp)
                    .clip(RoundedCornerShape(30.dp))
                    .background(Color(0xFF050507))
                    .border(1.dp, VcamOutline.copy(alpha = 0.45f), RoundedCornerShape(30.dp))
            ) {
                AndroidView(
                    factory = { ctx ->
                        TextureView(ctx).apply {
                            surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                                override fun onSurfaceTextureAvailable(st: SurfaceTexture, w: Int, h: Int) {
                                    state.controller.attachPreview(st, w, h)
                                    previewGen++
                                }
                                override fun onSurfaceTextureSizeChanged(st: SurfaceTexture, w: Int, h: Int) {
                                    previewGen++
                                }
                                override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                                    state.controller.detachPreview()
                                    return true
                                }
                                override fun onSurfaceTextureUpdated(st: SurfaceTexture) {}
                            }
                        }
                    },
                    update = { tv ->
                        val mirror = if (state.isFront) -1f else 1f
                        if (tv.scaleX != mirror) tv.scaleX = mirror
                        // previewGen is read so Compose re-runs this lambda after
                        // attachPreview() resolves the real SurfaceTexture buffer size.
                        val gen = previewGen
                        val bw = state.controller.previewSize?.width ?: 1920
                        val bh = state.controller.previewSize?.height ?: 1080
                        val rot = state.controller.previewRotationDegrees
                        val mode = state.previewTransformMode
                        android.util.Log.i("vcam", "preview_update gen=$gen buffer=${bw}x${bh} mode=$mode")
                        tv.post { configurePreviewTransform(tv, bw, bh, rot, mode) }
                    },
                    modifier = Modifier.fillMaxSize()
                )
                // scrims for legibility
                Box(
                    Modifier.fillMaxWidth().height(190.dp).align(Alignment.TopCenter)
                        .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.72f), Color.Transparent)))
                )
                Box(
                    Modifier.fillMaxWidth().height(150.dp).align(Alignment.BottomCenter)
                        .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.62f))))
                )
                if (state.gridOn) {
                    Canvas(Modifier.fillMaxSize()) {
                        val c = Color.White.copy(alpha = 0.20f)
                        for (i in 1..2) {
                            val x = size.width * i / 3f
                            val y = size.height * i / 3f
                            drawLine(c, Offset(x, 0f), Offset(x, size.height), 1f)
                            drawLine(c, Offset(0f, y), Offset(size.width, y), 1f)
                        }
                    }
                }
                // tap-to-focus layer
                Box(
                    Modifier.fillMaxSize().pointerInput(Unit) {
                        detectTapGestures { tap ->
                            val w = size.width.toFloat().coerceAtLeast(1f)
                            val h = size.height.toFloat().coerceAtLeast(1f)
                            var nx = (tap.x / w).coerceIn(0f, 1f)
                            val ny = (tap.y / h).coerceIn(0f, 1f)
                            if (state.isFront) nx = 1f - nx
                            state.controller.focusAt(nx, ny)
                            focusPoint = tap
                            focusSeq++
                            val seq = focusSeq
                            haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                            scope.launch {
                                delay(1400)
                                if (focusSeq == seq) focusPoint = null
                            }
                        }
                    }
                )

                // Overlay column
                Column(Modifier.fillMaxSize().statusBarsPadding().padding(horizontal = 12.dp)) {
                    Spacer(Modifier.height(8.dp))
                    // ----- Row 1: mode dropdown / XML pill / status badge / settings -----
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Box {
                            OverlayPill(
                                text = state.modeDropdownLabel(),
                                icon = state.modeDropdownIcon(),
                                trailingIcon = Icons.Rounded.ArrowDropDown,
                                onClick = { showModeMenu = true },
                                contentDescription = "Shooting mode"
                            )
                            DropdownMenu(expanded = showModeMenu, onDismissRequest = { showModeMenu = false }) {
                                DropdownMenuItem(
                                    text = { Text("Auto") },
                                    leadingIcon = { Icon(Icons.Rounded.AutoAwesome, null) },
                                    onClick = {
                                        state.mode = ShootingMode.Camera
                                        showModeMenu = false
                                    }
                                )
                                DropdownMenuItem(
                                    text = { Text("Night") },
                                    leadingIcon = { Icon(Icons.Rounded.NightsStay, null) },
                                    onClick = {
                                        state.mode = ShootingMode.NightSight
                                        showModeMenu = false
                                    }
                                )
                                DropdownMenuItem(
                                    text = { Text("Portrait") },
                                    leadingIcon = { Icon(Icons.Rounded.Person, null) },
                                    onClick = {
                                        state.mode = ShootingMode.Portrait
                                        showModeMenu = false
                                    }
                                )
                            }
                        }
                        Spacer(Modifier.weight(1f))
                        OverlayPill(
                            text = "XML: ${state.activePreset.name}",
                            icon = Icons.Rounded.Tune,
                            onClick = { showPresetSheet = true },
                            modifier = Modifier.widthIn(max = 128.dp),
                            contentDescription = "XML preset"
                        )
                        OverlayPill(
                            text = when {
                                state.isFront -> "YUV"
                                state.caps?.supportsRaw == true -> "RAW"
                                else -> "YUV"
                            },
                            active = !state.isFront && state.caps?.supportsRaw == true,
                            contentDescription = "Sensor stream"
                        )
                        OverlayPill(
                            text = "",
                            icon = Icons.Rounded.MoreHoriz,
                            onClick = { showQuickSheet = true },
                            contentDescription = "Quick settings"
                        )
                    }
                    Spacer(Modifier.height(10.dp))
                    // ----- Row 2: LMC-style quick tonal chips -----
                    Row(
                        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        OverlayPill(text = "JW", icon = Icons.Rounded.Palette, active = state.jw, onClick = { state.toggleJw() }, contentDescription = "Color transform toggle")
                        OverlayPill(text = "AWB", icon = Icons.Rounded.WbSunny, active = state.awbAuto, onClick = { state.toggleAwb() }, contentDescription = "Auto white balance")
                        OverlayPill(
                            text = if (abs(state.exposureCompSteps) > 0) "EV ${formatEvSteps(state.exposureCompSteps * (state.caps?.aeStep ?: 0.1f))}" else "EV",
                            icon = Icons.Rounded.Exposure,
                            active = state.evOpen || state.exposureCompSteps != 0,
                            onClick = { state.evOpen = !state.evOpen },
                            contentDescription = "Exposure compensation"
                        )
                        OverlayPill(
                            text = "AF",
                            icon = if (state.afLocked) Icons.Rounded.Lock else Icons.Rounded.LockOpen,
                            active = state.afLocked,
                            onClick = { state.toggleAfLock() },
                            contentDescription = "AF lock"
                        )
                        OverlayPill(text = "Macro", icon = Icons.Rounded.CenterFocusWeak, active = state.macro, onClick = { state.toggleMacro() }, contentDescription = "Macro focus bias")
                        OverlayPill(
                            text = state.tier.label,
                            icon = if (state.tier == QualityTier.MaxDetail) Icons.Rounded.AutoAwesome else null,
                            active = state.tier == QualityTier.MaxDetail,
                            onClick = { state.tier = if (state.tier == QualityTier.Normal) QualityTier.MaxDetail else QualityTier.Normal },
                            contentDescription = "Quality tier"
                        )
                    }

                    Spacer(Modifier.weight(1f))

                    // ----- EV drawer -----
                    AnimatedVisibility(
                        visible = state.evOpen,
                        enter = fadeIn(animationSpec = tween(180)) + slideInVertically(initialOffsetY = { it / 4 }),
                        exit = fadeOut(animationSpec = tween(140)) + slideOutVertically(targetOffsetY = { it / 4 })
                    ) {
                        val step = state.caps?.aeStep ?: 0.1f
                        val ev = state.exposureCompSteps * step
                        Column(
                            Modifier.padding(bottom = 8.dp).clip(RoundedCornerShape(20.dp))
                                .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.88f))
                                .border(1.dp, VcamOutline.copy(alpha = 0.5f), RoundedCornerShape(20.dp))
                                .padding(horizontal = 16.dp, vertical = 10.dp)
                        ) {
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Text("Exposure", style = MaterialTheme.typography.labelLarge, color = Color.White, modifier = Modifier.weight(1f))
                                Text(formatEvSteps(ev), style = MaterialTheme.typography.labelLarge, color = VcamLavender)
                            }
                            Slider(
                                value = ev.coerceIn(-2f, 2f),
                                onValueChange = { v -> state.setExposureComp((v / step).roundToInt()) },
                                valueRange = -2f..2f,
                                modifier = Modifier.height(32.dp)
                            )
                        }
                    }

                    // ----- recording / timer chip -----
                    if (state.recording) {
                        val infinite = rememberInfiniteTransition(label = "recPulse")
                        val pulse by infinite.animateFloat(
                            initialValue = 0.55f,
                            targetValue = 1f,
                            animationSpec = infiniteRepeatable(tween(700), RepeatMode.Reverse),
                            label = "recPulseAlpha"
                        )
                        Row(
                            Modifier.align(Alignment.CenterHorizontally).padding(bottom = 8.dp)
                                .clip(RoundedCornerShape(50))
                                .background(Color.Black.copy(alpha = 0.72f))
                                .border(1.dp, VcamDanger.copy(alpha = 0.5f), RoundedCornerShape(50))
                                .padding(horizontal = 16.dp, vertical = 7.dp),
                            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp)
                        ) {
                            Box(Modifier.size(9.dp).clip(CircleShape).background(VcamDanger.copy(alpha = pulse)))
                            Text(
                                String.format(java.util.Locale.US, "REC %02d:%02d", state.recordSeconds / 60, state.recordSeconds % 60),
                                color = Color.White, style = MaterialTheme.typography.labelLarge
                            )
                        }
                    }

                    // ----- horizon level -----
                    if (state.horizonOn && !state.isFront) {
                        HorizonIndicator(angleDeg = horizonAngle, modifier = Modifier.align(Alignment.CenterHorizontally).padding(bottom = 10.dp))
                    }

                    // ----- zoom pill (Tier 1) -----
                    Row(Modifier.align(Alignment.CenterHorizontally).padding(bottom = 14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ZoomPill(
                            zoom = state.zoom,
                            superRes = state.zoom > 1.05f,
                            onSelect = { z -> state.applyZoom(z) }
                        )
                    }
                }

                // ----- collapsible right-edge manual rail -----
                ManualRailHost(state, Modifier.align(Alignment.CenterEnd).padding(end = 8.dp))

                // ----- focus reticle -----
                focusPoint?.let { pt ->
                    val density = LocalDensity.current
                    FocusReticle(Modifier.align(Alignment.TopStart).padding(start = (pt.x / density.density - 32).dp, top = (pt.y / density.density - 32).dp))
                }

                // ----- timer countdown -----
                if (state.timerCount > 0) {
                    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.42f)), contentAlignment = Alignment.Center) {
                        Text("${state.timerCount}", color = Color.White, fontSize = 96.sp, fontWeight = FontWeight.Bold)
                    }
                }

                // ----- session loading subtle indicator -----
                if (!state.sessionReady && !state.capturing) {
                    Box(Modifier.align(Alignment.Center), contentAlignment = Alignment.Center) {
                        Text("Opening camera…", color = Color.White.copy(alpha = 0.85f), style = MaterialTheme.typography.labelLarge)
                    }
                }
            }

            // ------------------------- Bottom dock -------------------------
            Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 24.dp, vertical = 2.dp)) {
                Spacer(Modifier.height(6.dp))
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        Modifier.size(58.dp).clip(RoundedCornerShape(16.dp))
                            .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.86f))
                            .border(1.dp, VcamOutline.copy(alpha = 0.5f), RoundedCornerShape(16.dp))
                            .clickable(enabled = state.latestCapture != null) { state.screen = com.dwip.vcam.AppScreen.Viewer }
                            .semantics { contentDescription = "Open gallery preview" },
                        contentAlignment = Alignment.Center
                    ) {
                        val t = thumb
                        if (t != null) {
                            Image(t, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize().clip(RoundedCornerShape(16.dp)))
                        } else {
                            Icon(Icons.Rounded.PhotoLibrary, contentDescription = null, tint = VcamMuted, modifier = Modifier.size(24.dp))
                        }
                    }
                    Spacer(Modifier.weight(1f))
                    ShutterButton(
                        busy = state.capturing,
                        progress = state.progress,
                        onClick = { state.pressShutter() },
                        isVideoMode = state.mode == ShootingMode.Video,
                        isVideoRecording = state.recording,
                        enabled = !state.capturing
                    )
                    Spacer(Modifier.weight(1f))
                    TonalCircleButton(
                        icon = Icons.Rounded.FlipCameraAndroid,
                        onClick = {
                            if (state.capturing || state.recording) state.toast("Busy — try again in a moment") else state.controller.switchFacing()
                        },
                        contentDescription = "Flip camera",
                        enabled = !state.capturing && !state.recording
                    )
                }
                Spacer(Modifier.height(8.dp))
                ModeStrip(
                    state = state,
                    onModesClick = { showModesSheet = true }
                )
                Spacer(Modifier.height(6.dp))
            }
        }
    }

    if (showPresetSheet) {
        PresetSheet(
            state = state,
            onDismiss = { showPresetSheet = false },
            onOpenStudio = {
                showPresetSheet = false
                state.openStudio()
            }
        )
    }
    if (showQuickSheet) {
        QuickSettingsSheet(
            state = state,
            onDismiss = { showQuickSheet = false },
            onOpenStudio = {
                showQuickSheet = false
                state.openStudio()
            },
            onOpenDiagnostics = {
                showQuickSheet = false
                state.screen = com.dwip.vcam.AppScreen.Diagnostics
            }
        )
    }
    if (showModesSheet) {
        ModesSheet(
            state = state,
            onDismiss = { showModesSheet = false },
            onOpenStudio = {
                showModesSheet = false
                state.openStudio()
            },
            onOpenDiagnostics = {
                showModesSheet = false
                state.screen = com.dwip.vcam.AppScreen.Diagnostics
            }
        )
    }
}

private fun VcamState.modeDropdownLabel(): String = when (mode) {
    ShootingMode.NightSight -> "Night"
    ShootingMode.Portrait -> "Portrait"
    ShootingMode.Camera -> "Auto"
    ShootingMode.Video -> "Video"
}

private fun VcamState.modeDropdownIcon() = when (mode) {
    ShootingMode.NightSight -> Icons.Rounded.NightsStay
    ShootingMode.Portrait -> Icons.Rounded.Person
    ShootingMode.Camera -> Icons.Rounded.AutoAwesome
    ShootingMode.Video -> Icons.Rounded.Videocam
}

@Composable
private fun ZoomPill(zoom: Float, superRes: Boolean, onSelect: (Float) -> Unit) {
    val haptics = LocalHapticFeedback.current
    Row(
        modifier = Modifier
            .height(44.dp)
            .clip(RoundedCornerShape(50))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.84f))
            .border(1.dp, VcamOutline.copy(alpha = 0.5f), RoundedCornerShape(50))
            .padding(4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(2.dp)
    ) {
        listOf(1f to "1x", 2f to "2x").forEach { (z, label) ->
            val selected = abs(zoom - z) < 0.01f
            val bg by animateColorAsState(
                if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
                animationSpec = tween(180),
                label = "zoomBg"
            )
            val fg by animateColorAsState(
                if (selected) MaterialTheme.colorScheme.onSecondaryContainer else Color.White,
                animationSpec = tween(180),
                label = "zoomFg"
            )
            Box(
                Modifier
                    .height(36.dp)
                    .width(if (label.length > 2) 52.dp else 46.dp)
                    .clip(RoundedCornerShape(50))
                    .background(bg)
                    .clickable {
                        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                        onSelect(z)
                    },
                contentAlignment = Alignment.Center
            ) {
                Text(
                    label,
                    color = fg,
                    style = MaterialTheme.typography.labelLarge,
                    fontWeight = FontWeight.SemiBold
                )
            }
        }
        if (superRes) {
            Text(
                "SR",
                color = VcamLavender,
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.padding(start = 6.dp, end = 8.dp)
            )
        }
    }
}

@Composable
private fun FocusReticle(modifier: Modifier = Modifier) {
    val scale = remember { androidx.compose.animation.core.Animatable(1.35f) }
    val alpha = remember { androidx.compose.animation.core.Animatable(0f) }
    LaunchedEffect(Unit) {
        scale.animateTo(1f, animationSpec = spring(dampingRatio = 0.55f, stiffness = 500f))
        alpha.animateTo(1f, animationSpec = tween(220))
    }
    Canvas(modifier = modifier.size(68.dp).scale(scale.value)) {
        val a = alpha.value
        val c = Color.White.copy(alpha = 0.92f * a)
        drawCircle(color = c, radius = size.minDimension * 0.40f, style = androidx.compose.ui.graphics.drawscope.Stroke(width = 2.4.dp.toPx()))
        drawCircle(color = VcamLavender.copy(alpha = a), radius = size.minDimension * 0.065f)
    }
}

@Composable
private fun HorizonIndicator(angleDeg: Float, modifier: Modifier = Modifier) {
    val level = abs(angleDeg) < 1.6f
    val color = if (level) Color(0xFF8CF0A0) else Color.White.copy(alpha = 0.92f)
    val tilt by animateFloatAsState(targetValue = angleDeg.coerceIn(-25f, 25f), animationSpec = tween(120), label = "horizon")
    Row(modifier = modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Canvas(Modifier.size(width = 46.dp, height = 18.dp)) {
            val cy = size.height / 2f
            val dy = (tilt / 25f) * (size.height / 2f - 2f) * -1f
            drawLine(color, Offset(0f, cy + dy * 0.2f), Offset(size.width, cy - dy * 0.2f), strokeWidth = 2.4.dp.toPx(), cap = androidx.compose.ui.graphics.StrokeCap.Round)
        }
        Text("${abs(angleDeg).roundToInt()}°", color = color, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
        Canvas(Modifier.size(width = 46.dp, height = 18.dp)) {
            val cy = size.height / 2f
            val dy = (tilt / 25f) * (size.height / 2f - 2f) * -1f
            drawLine(color, Offset(0f, cy - dy * 0.2f), Offset(size.width, cy + dy * 0.2f), strokeWidth = 2.4.dp.toPx(), cap = androidx.compose.ui.graphics.StrokeCap.Round)
        }
    }
}

/**
 * Map the camera's sensor-oriented preview buffer into the portrait TextureView
 * with the correct clockwise rotation and aspect-preserving centre crop.
 */
private fun configurePreviewTransform(tv: TextureView, bw: Int, bh: Int, sensorRotation: Int, mode: Int) {
    if (bw <= 0 || bh <= 0 || tv.width <= 0 || tv.height <= 0) return
    val vw = tv.width.toFloat()
    val vh = tv.height.toFloat()
    val angle = when (mode) {
        1 -> 90f
        2 -> -90f
        3 -> 180f
        else -> 0f
    }
    val swapped = abs(angle) == 90f
    val effW = if (swapped) bh else bw
    val effH = if (swapped) bw else bh
    val scale = maxOf(vw / effW, vh / effH)
    val m = Matrix()
    m.setTranslate(-bw / 2f, -bh / 2f)
    if (angle != 0f) m.postRotate(angle)
    m.postScale(scale, scale)
    m.postTranslate(vw / 2f, vh / 2f)
    android.util.Log.i("vcam", "preview_transform buffer=${bw}x${bh} view=${tv.width}x${tv.height} sensorRot=$sensorRotation mode=$mode scale=$scale")
    tv.setTransform(m)
}

/** Screen-plane roll angle from the rotation vector sensor (0° = perfectly level). */
@Composable
private fun rememberHorizonAngle(enabled: Boolean): Float {
    val context = LocalContext.current
    var angle by remember { mutableFloatStateOf(0f) }
    DisposableEffect(enabled) {
        if (!enabled) return@DisposableEffect onDispose { }
        val sm = context.getSystemService(SensorManager::class.java)
        val sensor = sm?.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)
        val listener = object : SensorEventListener {
            private val r = FloatArray(9)
            override fun onSensorChanged(event: SensorEvent) {
                SensorManager.getRotationMatrixFromVector(r, event.values)
                val raw = Math.toDegrees(atan2(r[6].toDouble(), r[7].toDouble())).toFloat()
                angle = angle * 0.82f + raw * 0.18f
            }
            override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}
        }
        if (sensor != null) sm.registerListener(listener, sensor, SensorManager.SENSOR_DELAY_UI)
        onDispose { sm?.unregisterListener(listener) }
    }
    return angle
}

@Composable
private fun ModeStrip(state: VcamState, onModesClick: () -> Unit) {
    Row(
        modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        val canSwitch = !state.capturing
        listOf(ShootingMode.NightSight, ShootingMode.Portrait, ShootingMode.Camera, ShootingMode.Video).forEach { m ->
            val selected = state.mode == m
            ModeTab(
                label = m.label,
                selected = selected,
                onClick = {
                    if (!canSwitch) {
                        state.toast("Hold on — capture in progress")
                    } else if (state.recording && m != ShootingMode.Video) {
                        state.toast("Stop recording first")
                    } else {
                        state.mode = m
                    }
                }
            )
        }
        ModeTab(label = "Modes", selected = false, onClick = onModesClick)
    }
}

@Composable
private fun ModeTab(label: String, selected: Boolean, onClick: () -> Unit) {
    val haptics = LocalHapticFeedback.current
    val bg by animateColorAsState(
        if (selected) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.72f),
        animationSpec = tween(180),
        label = "modeTabBg"
    )
    val fg by animateColorAsState(
        if (selected) MaterialTheme.colorScheme.onSecondaryContainer else VcamMuted,
        animationSpec = tween(180),
        label = "modeTabFg"
    )
    Box(
        modifier = Modifier
            .height(38.dp)
            .clip(RoundedCornerShape(50))
            .background(bg)
            .border(1.dp, if (selected) Color.Transparent else VcamOutline.copy(alpha = 0.4f), RoundedCornerShape(50))
            .clickable(onClick = {
                haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                onClick()
            })
            .padding(horizontal = 14.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            label,
            color = fg,
            style = MaterialTheme.typography.labelLarge,
            maxLines = 1
        )
    }
}

/** Right-edge "mode" pill that reveals the manual ISO / Shutter / Focus rail. */
@Composable
private fun ManualRailHost(state: VcamState, modifier: Modifier = Modifier) {
    Column(modifier = modifier, horizontalAlignment = Alignment.End) {
        Box(
            Modifier
                .clip(RoundedCornerShape(topStart = 16.dp, bottomStart = 16.dp))
                .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.84f))
                .border(1.dp, VcamOutline.copy(alpha = 0.5f), RoundedCornerShape(topStart = 16.dp, bottomStart = 16.dp))
                .clickable { state.manualRailOpen = !state.manualRailOpen }
                .padding(horizontal = 5.dp, vertical = 20.dp),
            contentAlignment = Alignment.Center
        ) {
            Text(
                "mode",
                color = if (state.manualRailOpen) VcamLavender else Color.White.copy(alpha = 0.88f),
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.rotate(90f)
            )
        }
        AnimatedVisibility(visible = state.manualRailOpen, enter = fadeIn() + slideInVertically(initialOffsetY = { it / 6 }), exit = fadeOut()) {
            ManualRail(state)
        }
    }
}

@Composable
private fun ManualRail(state: VcamState) {
    val caps = state.caps
    val live = state.live
    val enabled = !state.isFront && caps != null && !state.capturing
    Column(
        Modifier
            .width(220.dp)
            .clip(RoundedCornerShape(20.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.92f))
            .border(1.dp, VcamOutline.copy(alpha = 0.55f), RoundedCornerShape(20.dp))
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Text("MANUAL", style = MaterialTheme.typography.labelSmall, color = VcamMuted)
        if (!enabled) {
            Text("Rear camera only", color = VcamMuted, style = MaterialTheme.typography.bodySmall)
        }
        // ---- ISO ----
        val manualIso = state.manual.iso
        RailHeader(
            label = "ISO",
            value = manualIso?.toString() ?: (live.iso?.toString() ?: "—"),
            manual = manualIso != null,
            enabled = enabled,
            onAuto = { state.updateManual { it.copy(iso = null) } },
            onManual = { state.updateManual { it.copy(iso = (live.iso ?: 200).coerceIn(caps?.isoMin ?: 100, caps?.isoMax ?: 3200)) } }
        )
        if (manualIso != null && caps != null) {
            Slider(
                value = manualIso.toFloat(),
                onValueChange = { v -> state.updateManual { it.copy(iso = v.roundToInt().coerceIn(caps.isoMin, caps.isoMax)) } },
                valueRange = caps.isoMin.toFloat()..minOf(caps.isoMax, 12800).toFloat(),
                modifier = Modifier.height(28.dp)
            )
        }
        // ---- Shutter ----
        val manualExp = state.manual.exposureNs
        RailHeader(
            label = "Shutter",
            value = formatExposure(manualExp ?: live.exposureNs),
            manual = manualExp != null,
            enabled = enabled,
            onAuto = { state.updateManual { it.copy(exposureNs = null) } },
            onManual = { state.updateManual { it.copy(exposureNs = live.exposureNs ?: 10_000_000L) } }
        )
        if (manualExp != null && caps != null) {
            val maxExp = minOf(caps.exposureMaxNs, 500_000_000L).coerceAtLeast(caps.exposureMinNs + 1000L)
            val minExp = maxOf(caps.exposureMinNs, 500_000L)
            val t = (kotlin.math.ln(manualExp.toDouble().coerceIn(minExp.toDouble(), maxExp.toDouble())) - kotlin.math.ln(minExp.toDouble())) /
                (kotlin.math.ln(maxExp.toDouble()) - kotlin.math.ln(minExp.toDouble()))
            Slider(
                value = t.toFloat().coerceIn(0f, 1f),
                onValueChange = { v ->
                    val ns = kotlin.math.exp(kotlin.math.ln(minExp.toDouble()) + v * (kotlin.math.ln(maxExp.toDouble()) - kotlin.math.ln(minExp.toDouble()))).toLong()
                    state.updateManual { it.copy(exposureNs = ns.coerceIn(caps.exposureMinNs, caps.exposureMaxNs)) }
                },
                valueRange = 0f..1f,
                modifier = Modifier.height(28.dp)
            )
        }
        // ---- Focus ----
        val manualFocus = state.manual.focusDistance
        RailHeader(
            label = "Focus",
            value = formatFocus(manualFocus ?: live.focusDiopters),
            manual = manualFocus != null,
            enabled = enabled && (caps?.afModes?.isNotEmpty() == true),
            onAuto = { state.updateManual { it.copy(focusDistance = null) } },
            onManual = { state.updateManual { it.copy(focusDistance = live.focusDiopters ?: 0f) } }
        )
        if (manualFocus != null && caps != null && caps.minFocusDistance > 0f) {
            Slider(
                value = manualFocus.coerceIn(0f, caps.minFocusDistance),
                onValueChange = { v -> state.updateManual { it.copy(focusDistance = v) } },
                valueRange = 0f..caps.minFocusDistance,
                modifier = Modifier.height(28.dp)
            )
        }
        Text(
            "ISO ${live.iso ?: "—"} · ${formatExposure(live.exposureNs)} · ${formatFocus(live.focusDiopters)}",
            color = VcamMuted, style = MaterialTheme.typography.labelSmall
        )
    }
}

@Composable
private fun RailHeader(label: String, value: String, manual: Boolean, enabled: Boolean, onAuto: () -> Unit, onManual: () -> Unit) {
    val haptics = LocalHapticFeedback.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = Color.White, style = MaterialTheme.typography.labelMedium, modifier = Modifier.width(56.dp))
        Text(value, color = VcamLavender, style = MaterialTheme.typography.labelLarge, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Box(
            Modifier
                .clip(RoundedCornerShape(50))
                .background(if (manual) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceContainerHigh)
                .clickable(enabled = enabled) {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    if (manual) onAuto() else onManual()
                }
                .padding(horizontal = 10.dp, vertical = 4.dp)
        ) {
            Text(
                if (manual) "MANUAL" else "AUTO",
                color = if (manual) MaterialTheme.colorScheme.onSecondaryContainer else Color.White,
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.SemiBold
            )
        }
    }
}