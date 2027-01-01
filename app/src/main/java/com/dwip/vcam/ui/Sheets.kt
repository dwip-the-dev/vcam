package com.dwip.vcam.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.FileOpen
import androidx.compose.material.icons.rounded.Layers
import androidx.compose.material.icons.rounded.Memory
import androidx.compose.material.icons.rounded.RadioButtonUnchecked
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.dwip.vcam.FlashChoice
import com.dwip.vcam.VcamState
import com.dwip.vcam.data.ImportOutcome
import com.dwip.vcam.data.Preset
import com.dwip.vcam.ui.components.SegmentedPill
import com.dwip.vcam.ui.theme.VcamBlack
import com.dwip.vcam.ui.theme.VcamLavender
import com.dwip.vcam.ui.theme.VcamMuted
import com.dwip.vcam.ui.theme.VcamSurfaceHigh
import com.dwip.vcam.ui.theme.VcamSurfaceHigher

@Composable
private fun SheetHeader(title: String, subtitle: String? = null, onClose: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.headlineSmall, color = Color.White, fontWeight = FontWeight.SemiBold)
            if (subtitle != null) {
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = VcamMuted, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        IconButton(
            onClick = onClose,
            modifier = Modifier.size(40.dp).clip(CircleShape).background(VcamSurfaceHigh)
        ) {
            Icon(Icons.Rounded.Close, contentDescription = "Close", tint = Color.White)
        }
    }
}

// ---------------------------------------------------------------------------
// Preset switcher sheet
// ---------------------------------------------------------------------------
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PresetSheet(state: VcamState, onDismiss: () -> Unit, onOpenStudio: () -> Unit) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val context = LocalContext.current
    val xmlPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            when (val outcome = state.repo.importPresetFromUri(uri)) {
                is ImportOutcome.Success -> {
                    state.refreshPresets()
                    state.applyPreset(outcome.preset)
                    state.toast(outcome.message)
                    onDismiss()
                }
                is ImportOutcome.LmcDetected -> state.toast(outcome.message)
                is ImportOutcome.Failure -> state.toast(outcome.message)
            }
        }
    }
    val cubePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            when (val outcome = state.repo.importLutFromUri(uri)) {
                is ImportOutcome.Success -> {
                    state.refreshPresets()
                    state.toast(outcome.message)
                }
                is ImportOutcome.LmcDetected -> state.toast(outcome.message)
                is ImportOutcome.Failure -> state.toast(outcome.message)
            }
        }
    }
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        contentColor = Color.White,
        dragHandle = { Surface(Modifier.padding(vertical = 8.dp).size(width = 44.dp, height = 4.dp), shape = RoundedCornerShape(50), color = VcamMuted.copy(alpha = 0.5f)) {} }
    ) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(bottom = 16.dp)) {
            SheetHeader("XML Presets", "One fixed schema, shared by the engine, the camera and Preset Studio", onDismiss)
            Spacer(Modifier.height(8.dp))
            Column(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = 360.dp)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 8.dp)
            ) {
                state.presets.forEach { p ->
                    PresetRow(
                        preset = p,
                        selected = p.id == state.activePreset.id,
                        onClick = {
                            state.applyPreset(p)
                            state.toast("Preset '${p.name}' active")
                            onDismiss()
                        }
                    )
                }
            }
            Spacer(Modifier.height(10.dp))
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 20.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Button(
                    onClick = onOpenStudio,
                    modifier = Modifier.weight(1f),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = MaterialTheme.colorScheme.primary,
                        contentColor = MaterialTheme.colorScheme.onPrimary
                    )
                ) {
                    Icon(Icons.Rounded.Tune, null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Preset Studio")
                }
                OutlinedButton(onClick = { xmlPicker.launch(arrayOf("text/xml", "application/xml", "text/plain", "*/*")) }) {
                    Icon(Icons.Rounded.FileOpen, null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(5.dp))
                    Text("Import XML")
                }
                OutlinedButton(onClick = { cubePicker.launch(arrayOf("*/*")) }) {
                    Icon(Icons.Rounded.Layers, null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(5.dp))
                    Text("LUT")
                }
            }
            Text(
                "Presets are also exported to DCIM/vcam/presets · LUTs live in app storage (${state.luts.size} loaded)",
                style = MaterialTheme.typography.labelSmall,
                color = VcamMuted,
                modifier = Modifier.padding(horizontal = 20.dp, vertical = 10.dp)
            )
        }
    }
}

@Composable
private fun PresetRow(preset: Preset, selected: Boolean, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp, vertical = 3.dp),
        shape = RoundedCornerShape(16.dp),
        color = if (selected) MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.35f) else Color.Transparent,
        tonalElevation = if (selected) 2.dp else 0.dp
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(
                if (selected) Icons.Rounded.CheckCircle else Icons.Rounded.RadioButtonUnchecked,
                contentDescription = null,
                tint = if (selected) VcamLavender else VcamMuted,
                modifier = Modifier.size(22.dp)
            )
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(preset.name, style = MaterialTheme.typography.titleMedium, color = Color.White, fontWeight = FontWeight.SemiBold)
                val fmt = when (preset.outputFormat) {
                    "png16" -> "PNG16"
                    "dng" -> "DNG"
                    else -> "JPEG ${preset.jpegQuality}"
                }
                val lut = if (preset.lutFile != "none" && preset.lutStrength > 0f) " · LUT ${preset.lutFile}" else ""
                Text(
                    "${preset.burstFrames}–${preset.maxDetailFrames} frames · sharpen ${"%.2f".format(preset.sharpen)} · $fmt$lut",
                    style = MaterialTheme.typography.bodySmall,
                    color = VcamMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            if (selected) {
                Surface(shape = RoundedCornerShape(50), color = VcamLavender.copy(alpha = 0.18f)) {
                    Text(
                        "ACTIVE",
                        style = MaterialTheme.typography.labelSmall,
                        color = VcamLavender,
                        fontWeight = FontWeight.Bold,
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 3.dp)
                    )
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Quick settings sheet (mirrors the reference mockup's right screen)
// ---------------------------------------------------------------------------
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QuickSettingsSheet(state: VcamState, onDismiss: () -> Unit, onOpenStudio: () -> Unit, onOpenDiagnostics: () -> Unit) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val caps = state.caps
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        contentColor = Color.White
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(bottom = 18.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            SheetHeader("Quick settings", onClose = onDismiss)
            Spacer(Modifier.height(2.dp))

            Column(Modifier.padding(horizontal = 20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Flash", style = MaterialTheme.typography.labelLarge, color = Color.White, fontWeight = FontWeight.SemiBold)
                SegmentedPill(
                    options = FlashChoice.entries.map { it.label },
                    selectedIndex = state.flash.ordinal,
                    onSelect = { state.chooseFlash(FlashChoice.entries[it]) },
                    modifier = Modifier.fillMaxWidth(),
                    enabled = caps?.hasFlash == true && !state.isFront && !state.capturing
                )
            }
            Column(Modifier.padding(horizontal = 20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Timer", style = MaterialTheme.typography.labelLarge, color = Color.White, fontWeight = FontWeight.SemiBold)
                SegmentedPill(
                    options = listOf("Off", "3 sec", "10 sec"),
                    selectedIndex = when (state.timerSec) {
                        3 -> 1
                        10 -> 2
                        else -> 0
                    },
                    onSelect = { state.timerSec = listOf(0, 3, 10)[it] },
                    modifier = Modifier.fillMaxWidth()
                )
            }
            Column(Modifier.padding(horizontal = 20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Capture format", style = MaterialTheme.typography.labelLarge, color = Color.White, fontWeight = FontWeight.SemiBold)
                SegmentedPill(
                    options = listOf("JPEG 4:4:4", "PNG 16-bit", "DNG Master"),
                    selectedIndex = when (state.outputFormat) {
                        "png16" -> 1
                        "dng" -> 2
                        else -> 0
                    },
                    onSelect = { state.chooseOutputFormat(listOf("jpeg", "png16", "dng")[it]) },
                    modifier = Modifier.fillMaxWidth()
                )
            }
            Card(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp),
                shape = RoundedCornerShape(16.dp),
                colors = CardDefaults.cardColors(containerColor = VcamSurfaceHigh.copy(alpha = 0.5f))
            ) {
                Column(Modifier.padding(horizontal = 14.dp, vertical = 4.dp)) {
                    ToggleRow("Horizon level", "Subtle roll indicator on the viewfinder", state.horizonOn) { state.horizonOn = it }
                    ToggleRow("Composition grid", "Rule-of-thirds lines", state.gridOn) { state.gridOn = it }
                    ToggleRow(
                        "HDR exposure bracket (±2 EV)",
                        "Adds under/over-exposed RAW frames to the burst (Max Detail recommended)",
                        state.bracketHdr
                    ) { state.bracketHdr = it }
                }
            }
            Surface(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 20.dp),
                shape = RoundedCornerShape(14.dp),
                color = VcamBlack.copy(alpha = 0.4f)
            ) {
                Text(
                    buildString {
                        append("Photo · ")
                        if (state.isFront) append("front YUV single shot")
                        else if (caps?.supportsRaw == true) append("${caps.rawWidth}×${caps.rawHeight} RAW10 burst (${state.plannedFrames()} frames)")
                        else append("YUV fallback")
                        append(" · ")
                        append(
                            when (state.outputFormat) {
                                "png16" -> "16-bit PNG master"
                                "dng" -> "Linear DNG master"
                                else -> "JPEG ${state.activePreset.jpegQuality}% 4:4:4"
                            }
                        )
                        val z = state.zoom
                        if (z > 1.05f) append(" · ${"%.1f".format(z)}x super-res zoom")
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = VcamMuted,
                    modifier = Modifier.padding(12.dp)
                )
            }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 20.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                FilledTonalButton(onClick = onOpenStudio, modifier = Modifier.weight(1f)) {
                    Icon(Icons.Rounded.Tune, null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Preset Studio")
                }
                OutlinedButton(onClick = onOpenDiagnostics, modifier = Modifier.weight(1f)) {
                    Icon(Icons.Rounded.Memory, null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Diagnostics")
                }
            }
        }
    }
}

@Composable
private fun ToggleRow(title: String, subtitle: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge, color = Color.White, fontWeight = FontWeight.Medium)
            Text(subtitle, style = MaterialTheme.typography.bodySmall, color = VcamMuted)
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}

// ---------------------------------------------------------------------------
// "Modes" drawer: lean hub for Preset Studio, capture format, diagnostics
// ---------------------------------------------------------------------------
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ModesSheet(state: VcamState, onDismiss: () -> Unit, onOpenStudio: () -> Unit, onOpenDiagnostics: () -> Unit) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val caps = state.caps
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        contentColor = Color.White
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(bottom = 18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            SheetHeader("Modes", "Zero bloat — only what improves image quality", onDismiss)
            DrawerRow(Icons.Rounded.Tune, "Preset Studio", "Edit color science with live native previews and export XML", onOpenStudio)
            DrawerRow(Icons.Rounded.Memory, "Engine Diagnostics", "Device probe, JNI info, last capture timings (align / merge / colour / encode)", onOpenDiagnostics)
            Column(Modifier.padding(horizontal = 20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Capture format", style = MaterialTheme.typography.labelLarge, color = Color.White, fontWeight = FontWeight.SemiBold)
                SegmentedPill(
                    options = listOf("High-Quality JPEG", "16-bit PNG", "DNG Master"),
                    selectedIndex = when (state.outputFormat) {
                        "png16" -> 1
                        "dng" -> 2
                        else -> 0
                    },
                    onSelect = { state.chooseOutputFormat(listOf("jpeg", "png16", "dng")[it]) },
                    modifier = Modifier.fillMaxWidth()
                )
                Text(
                    when (state.outputFormat) {
                        "png16" -> "Lossless 16-bit RGB PNG of the fully graded image (no JPEG compression)."
                        "dng" -> "16-bit linear DNG master (scene-linear, post-CCM, pre-grade) for Lightroom / Darktable."
                        else -> "JPEG at preset quality with 4:4:4 chroma (no subsampling) — minimal artifacts."
                    },
                    style = MaterialTheme.typography.bodySmall, color = VcamMuted
                )
            }
            Column(Modifier.padding(horizontal = 20.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Sensor stream", style = MaterialTheme.typography.labelLarge, color = Color.White, fontWeight = FontWeight.SemiBold)
                Text(
                    when {
                        state.isFront -> "Front camera: safe YUV_420_888 single frame (no RAW, no burst)."
                        caps?.supportsRaw == true -> "Rear main sensor: ${caps.rawWidth}×${caps.rawHeight} RAW10 (16-bit container) multi-frame burst. 50MP remosaic (8192×6144) is a vivo-private mode, not exposed to third-party Camera2."
                        else -> "Rear camera: YUV_420_888 single-frame fallback (RAW not available on this device)."
                    },
                    style = MaterialTheme.typography.bodySmall, color = VcamMuted
                )
            }
            Box(Modifier.padding(horizontal = 20.dp)) {
                Button(
                    onClick = onDismiss,
                    modifier = Modifier.fillMaxWidth(),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = MaterialTheme.colorScheme.secondaryContainer,
                        contentColor = MaterialTheme.colorScheme.onSecondaryContainer
                    )
                ) { Text("Done") }
            }
        }
    }
}

@Composable
private fun DrawerRow(icon: ImageVector, title: String, subtitle: String, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp),
        shape = RoundedCornerShape(16.dp),
        color = VcamSurfaceHigh.copy(alpha = 0.4f)
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Box(
                Modifier.size(44.dp).clip(RoundedCornerShape(14.dp)).background(MaterialTheme.colorScheme.secondaryContainer),
                contentAlignment = Alignment.Center
            ) {
                Icon(icon, null, tint = MaterialTheme.colorScheme.onSecondaryContainer, modifier = Modifier.size(22.dp))
            }
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium, color = Color.White, fontWeight = FontWeight.SemiBold)
                Text(subtitle, style = MaterialTheme.typography.bodySmall, color = VcamMuted)
            }
            Icon(Icons.Rounded.ChevronRight, null, tint = VcamMuted)
        }
    }
}

@Composable
fun PermissionScreen(onRequest: () -> Unit) {
    Box(
        Modifier
            .fillMaxSize()
            .background(Brush.radialGradient(listOf(Color(0xFF1A1030), VcamBlack))),
        contentAlignment = Alignment.Center
    ) {
        Card(
            modifier = Modifier
                .padding(32.dp)
                .fillMaxWidth(),
            shape = RoundedCornerShape(28.dp),
            colors = CardDefaults.cardColors(containerColor = VcamSurfaceHigh.copy(alpha = 0.6f)),
            elevation = CardDefaults.cardElevation(defaultElevation = 8.dp)
        ) {
            Column(
                Modifier.padding(28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                Surface(shape = CircleShape, color = VcamLavender.copy(alpha = 0.18f)) {
                    Icon(Icons.Rounded.AutoAwesome, null, tint = VcamLavender, modifier = Modifier.padding(14.dp).size(40.dp))
                }
                Text("vcam needs the camera", style = MaterialTheme.typography.headlineSmall, color = Color.White, fontWeight = FontWeight.SemiBold)
                Text(
                    "vcam processes RAW bursts on-device with its Rust + C engine. No photos leave your phone.",
                    style = MaterialTheme.typography.bodyMedium, color = VcamMuted
                )
                Button(
                    onClick = onRequest,
                    modifier = Modifier.fillMaxWidth(),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = MaterialTheme.colorScheme.primary,
                        contentColor = MaterialTheme.colorScheme.onPrimary
                    )
                ) {
                    Icon(Icons.Rounded.Add, null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Grant camera permission")
                }
            }
        }
    }
}