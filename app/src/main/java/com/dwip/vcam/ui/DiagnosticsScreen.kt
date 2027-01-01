package com.dwip.vcam.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Memory
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.PhotoCamera
import androidx.compose.material.icons.rounded.Storage
import androidx.compose.material.icons.automirrored.rounded.Notes
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.dwip.vcam.VcamState
import com.dwip.vcam.engine.NativeEngine
import com.dwip.vcam.ui.theme.VcamBlack
import com.dwip.vcam.ui.theme.VcamGood
import com.dwip.vcam.ui.theme.VcamLavender
import com.dwip.vcam.ui.theme.VcamMuted
import com.dwip.vcam.ui.theme.VcamSurfaceHigh
import com.dwip.vcam.ui.theme.VcamWarn
import org.json.JSONObject

private fun pretty(json: String): String = runCatching { JSONObject(json).toString(2) }.getOrDefault(json)

@Composable
fun DiagnosticsScreen(state: VcamState, onBack: () -> Unit) {
    var refreshTick by remember { mutableStateOf(0) }
    val caps = state.caps
    val info = remember(refreshTick) { pretty(NativeEngine.safeEngineInfo()) }
    val stats = remember(refreshTick, state.lastEngineStats) { pretty(state.lastEngineStats) }
    val preset = state.activePreset

    Column(
        Modifier
            .fillMaxSize()
            .background(Brush.verticalGradient(listOf(VcamBlack, Color(0xFF05050A))))
            .statusBarsPadding()
            .navigationBarsPadding()
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            IconButton(onClick = onBack) {
                Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back", tint = Color.White)
            }
            Column(Modifier.weight(1f)) {
                Text("Engine Diagnostics", style = MaterialTheme.typography.titleLarge, color = Color.White)
                Text(
                    "Device probe · JNI info · last capture timings",
                    style = MaterialTheme.typography.bodySmall,
                    color = VcamMuted
                )
            }
            IconButton(onClick = { refreshTick++ }) {
                Icon(Icons.Rounded.Refresh, contentDescription = "Refresh", tint = Color.White)
            }
        }

        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 14.dp, vertical = 4.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            DiagCard("Active preset", Icons.Rounded.Tune, VcamLavender) {
                Text("${preset.name} (${preset.id})", color = VcamLavender, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                Mono("burst ${preset.burstFrames} / max-detail ${preset.maxDetailFrames} · JPEG ${preset.jpegQuality} · 4:4:4\n" +
                    "LUT ${preset.lutFile} @ ${preset.lutStrength} · clarity ${preset.clarity} · sharpen ${preset.sharpen}\n" +
                    "format override: ${state.outputFormat} · tier: ${state.tier.label} · zoom: ${"%.2f".format(state.zoom)}x (super-res)")
            }
            DiagCard("Active camera", Icons.Rounded.PhotoCamera, VcamGood) {
                if (caps == null) {
                    Text("No camera characteristics yet", color = VcamMuted, style = MaterialTheme.typography.bodyMedium)
                } else {
                    Mono(
                        buildString {
                            appendLine("id=${caps.cameraId} ${if (caps.isFront) "front" else "rear"} · ${caps.model}")
                            appendLine("hardwareLevel=${caps.hardwareLevel} (3=FULL) · orientation=${caps.sensorOrientation}°")
                            appendLine("activeArray=${caps.activeArray.width()}x${caps.activeArray.height()} · CFA index=${caps.cfaIndex} (0=RGGB)")
                            appendLine("RAW=${caps.supportsRaw} (${caps.rawWidth}x${caps.rawHeight}) · YUV=${caps.yuvWidth}x${caps.yuvHeight}")
                            appendLine("black=${caps.blackLevel} white=${caps.whiteLevel} · ISO ${caps.isoMin}..${caps.isoMax}")
                            appendLine("exposure ${caps.exposureMinNs / 1000}µs..${caps.exposureMaxNs / 1_000_000}ms · OIS=${caps.hasOis} · flash=${caps.hasFlash}")
                            appendLine("lens ${caps.focalLength}mm f/${caps.aperture} · sensor ${"%.2f".format(caps.sensorWidthMm)}x${"%.2f".format(caps.sensorHeightMm)}mm")
                            appendLine("AE step=${caps.aeStep} EV · AF modes=${caps.afModes} · minFocus=${caps.minFocusDistance}D")
                            append("ids: rear=${caps.rearId} front=${caps.frontId}")
                        }
                    )
                }
            }
            DiagCard("Last capture", Icons.Rounded.Storage, VcamWarn) {
                if (stats.trim() == "{}") {
                    Text("No capture finished yet this session", color = VcamMuted, style = MaterialTheme.typography.bodyMedium)
                } else {
                    Mono(stats)
                }
                val lo = state.lastOutcome
                if (lo != null) {
                    Spacer(Modifier.padding(top = 4.dp))
                    Mono("saved: ${lo.displayName} · ${lo.format} · wall ${lo.totalMs} ms")
                }
            }
            DiagCard("Preview calibration", Icons.Rounded.Tune, VcamLavender) {
                Mono(state.previewInfo() + "\nviewfinder transform=${state.previewTransformMode}")
                Spacer(Modifier.height(6.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf("0°", "+90°", "-90°", "180°").forEachIndexed { idx, label ->
                        FilterChip(
                            selected = state.previewTransformMode == idx,
                            onClick = { state.previewTransformMode = idx },
                            label = { Text(label, style = MaterialTheme.typography.labelSmall) },
                            colors = FilterChipDefaults.filterChipColors(
                                selectedContainerColor = MaterialTheme.colorScheme.primaryContainer,
                                selectedLabelColor = MaterialTheme.colorScheme.onPrimaryContainer
                            )
                        )
                    }
                }
                Text("Tap a rotation, then press Back to inspect the live viewfinder.", style = MaterialTheme.typography.bodySmall, color = VcamMuted, modifier = Modifier.padding(top = 4.dp))
            }
            DiagCard("Native engine (JNI)", Icons.Rounded.Memory, VcamLavender) {
                Mono(info)
            }
            DiagCard("Notes", Icons.AutoMirrored.Rounded.Notes, VcamMuted) {
                Mono(
                    "Rear path: RAW10 4096x3072 burst → f16 streaming merge (≤30 frames) → denoise → colour → encoder.\n" +
                        "Front path: single YUV_420_888 frame, no RAW/burst, natural XML, automatic fallback to rear on any error.\n" +
                        "50MP remosaic is a vivo-private sensor mode; third-party Camera2 sees max 4096x3072. Super-res zoom reconstructs a full-resolution grid from sub-pixel aligned frames."
                )
            }
            Spacer(Modifier.height(8.dp))
        }
    }
}

@Composable
private fun DiagCard(title: String, icon: ImageVector, accent: Color, content: @Composable () -> Unit) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.cardColors(containerColor = VcamSurfaceHigh.copy(alpha = 0.6f)),
        elevation = CardDefaults.cardElevation(defaultElevation = 2.dp)
    ) {
        Column(Modifier.padding(16.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Surface(shape = RoundedCornerShape(10.dp), color = accent.copy(alpha = 0.18f)) {
                    Icon(icon, contentDescription = null, tint = accent, modifier = Modifier.padding(6.dp).size(18.dp))
                }
                Text(title, style = MaterialTheme.typography.labelLarge, color = Color.White, fontWeight = FontWeight.SemiBold)
            }
            Spacer(Modifier.height(8.dp))
            content()
        }
    }
}

@Composable
private fun Mono(text: String) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
        color = Color.Black.copy(alpha = 0.35f)
    ) {
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(10.dp)) {
            Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
        }
    }
}