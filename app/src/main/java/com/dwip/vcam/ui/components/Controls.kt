package com.dwip.vcam.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.spring
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.Canvas
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import com.dwip.vcam.ui.theme.VcamLavender
import com.dwip.vcam.ui.theme.VcamOnLavender
import com.dwip.vcam.ui.theme.VcamOutline
import com.dwip.vcam.ui.theme.VcamSurfaceHigh
import java.util.Locale

private val GlassStroke = Brush.linearGradient(
    listOf(Color.White.copy(alpha = 0.30f), Color.White.copy(alpha = 0.06f), Color.Transparent)
)

/** Compact pill that sits on top of the viewfinder. Resting = surfaceContainerHigh, active = secondaryContainer. */
@Composable
fun OverlayPill(
    text: String,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    active: Boolean = false,
    onClick: (() -> Unit)? = null,
    contentDescription: String? = null,
    trailingIcon: ImageVector? = null
) {
    val haptics = LocalHapticFeedback.current
    val bg by animateColorAsState(
        targetValue = if (active) MaterialTheme.colorScheme.secondaryContainer
        else MaterialTheme.colorScheme.surfaceContainerHigh,
        animationSpec = tween(220),
        label = "pillBg"
    )
    val fg = if (active) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface
    val scale by animateFloatAsState(if (active) 1.04f else 1f, animationSpec = spring(dampingRatio = 0.7f), label = "pillScale")

    Row(
        modifier = modifier
            .height(36.dp)
            .scale(scale)
            .clip(RoundedCornerShape(50))
            .background(bg.copy(alpha = if (active) 1f else 0.82f))
            .border(1.dp, if (active) Color.Transparent else VcamOutline.copy(alpha = 0.55f), RoundedCornerShape(50))
            .then(
                if (onClick != null) Modifier.clickable(role = Role.Button) {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    onClick()
                } else Modifier
            )
            .then(if (contentDescription != null) Modifier.semantics { this.contentDescription = contentDescription } else Modifier)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = fg, modifier = Modifier.size(17.dp))
        }
        Text(
            text = text,
            color = fg,
            style = MaterialTheme.typography.labelLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        if (trailingIcon != null) {
            Icon(trailingIcon, contentDescription = null, tint = fg, modifier = Modifier.size(18.dp))
        }
    }
}

/** M3-dark tonal circular button (56dp by default) with press scale + haptics. */
@Composable
fun TonalCircleButton(
    icon: ImageVector,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = 56.dp,
    contentDescription: String,
    enabled: Boolean = true,
    container: Color = VcamSurfaceHigh,
    tint: Color = Color.White
) {
    val haptics = LocalHapticFeedback.current
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.90f else 1f, animationSpec = spring(dampingRatio = 0.6f), label = "tonalScale")

    Box(
        modifier = modifier
            .size(size)
            .scale(scale)
            .clip(CircleShape)
            .background(container.copy(alpha = 0.86f))
            .border(1.dp, GlassStroke, CircleShape)
            .clickable(
                enabled = enabled,
                role = Role.Button,
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                    onClick()
                }
            )
            .semantics { this.contentDescription = contentDescription }
            .alpha(if (enabled) 1f else 0.45f),
        contentAlignment = Alignment.Center
    ) {
        Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(size * 0.42f))
    }
}

/** Outlined pill with N text segments. */
@Composable
fun SegmentedPill(
    options: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true
) {
    val haptics = LocalHapticFeedback.current
    Row(
        modifier = modifier
            .height(42.dp)
            .clip(RoundedCornerShape(50))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.78f))
            .border(1.dp, VcamOutline.copy(alpha = 0.6f), RoundedCornerShape(50))
            .padding(2.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        options.forEachIndexed { index, label ->
            val selected = index == selectedIndex
            val bg by animateColorAsState(
                if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
                animationSpec = tween(200),
                label = "segBg"
            )
            val fg by animateColorAsState(
                if (selected) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant,
                animationSpec = tween(200),
                label = "segFg"
            )
            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(36.dp)
                    .clip(RoundedCornerShape(50))
                    .background(bg)
                    .clickable(enabled = enabled, role = Role.Tab) {
                        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                        onSelect(index)
                    },
                contentAlignment = Alignment.Center
            ) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (selected) {
                        Icon(
                            Icons.Rounded.Check,
                            contentDescription = null,
                            tint = fg,
                            modifier = Modifier.size(14.dp)
                        )
                    }
                    Text(label, color = fg, style = MaterialTheme.typography.labelMedium, maxLines = 1)
                }
            }
            if (index < options.lastIndex) {
                Box(Modifier.width(1.dp).height(22.dp).background(VcamOutline.copy(alpha = 0.7f)))
            }
        }
    }
}

/**
 * 84dp shutter with an animated M3 progress ring for multi-frame RAW capture + native merge.
 */
@Composable
fun ShutterButton(
    busy: Boolean,
    progress: Float,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    isVideoRecording: Boolean = false,
    isVideoMode: Boolean = false,
    enabled: Boolean = true
) {
    val haptics = LocalHapticFeedback.current
    val ringSize = 84.dp
    val ringStroke = 4.5.dp
    val innerDiameter = 62.dp
    val p by animateFloatAsState(targetValue = progress.coerceIn(0f, 1f), animationSpec = tween(180), label = "progress")
    val innerScale by animateFloatAsState(if (busy) 0.86f else 1f, animationSpec = tween(160), label = "shutterScale")
    val pressScale by animateFloatAsState(if (busy) 1f else 1f, label = "shutterPress")
    val innerColor = when {
        isVideoMode && isVideoRecording -> Color(0xFFFF5252)
        isVideoMode -> VcamLavender
        else -> VcamLavender
    }
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val outerScale by animateFloatAsState(if (pressed && enabled) 0.94f else 1f, animationSpec = spring(dampingRatio = 0.6f), label = "shutterOuter")

    Box(
        modifier = modifier
            .size(ringSize)
            .scale(outerScale)
            .clickable(
                enabled = enabled,
                role = Role.Button,
                interactionSource = interactionSource,
                indication = null,
                onClick = {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    onClick()
                }
            )
            .semantics { contentDescription = if (busy) "Capturing" else "Shutter" },
        contentAlignment = Alignment.Center
    ) {
        Canvas(modifier = Modifier.size(ringSize)) {
            val stroke = ringStroke.toPx()
            val inset = stroke / 2f
            val arcSize = Size(size.width - stroke, size.height - stroke)
            drawArc(
                color = Color.White.copy(alpha = 0.22f),
                startAngle = 0f, sweepAngle = 360f, useCenter = false,
                topLeft = Offset(inset, inset), size = arcSize,
                style = Stroke(width = stroke, cap = StrokeCap.Round)
            )
            if (busy) {
                drawArc(
                    color = Color.White, startAngle = -90f, sweepAngle = 360f * p, useCenter = false,
                    topLeft = Offset(inset, inset), size = arcSize,
                    style = Stroke(width = stroke, cap = StrokeCap.Round)
                )
                drawArc(
                    color = VcamLavender, startAngle = -90f, sweepAngle = 360f * p, useCenter = false,
                    topLeft = Offset(inset, inset), size = arcSize,
                    style = Stroke(width = stroke * 0.45f, cap = StrokeCap.Round)
                )
            }
        }
        Box(
            modifier = Modifier
                .size(innerDiameter)
                .scale(innerScale)
                .clip(CircleShape)
                .background(innerColor)
                .alpha(if (enabled) 1f else 0.5f),
            contentAlignment = Alignment.Center
        ) {
            if (isVideoMode && isVideoRecording) {
                Box(Modifier.size(22.dp).clip(RoundedCornerShape(5.dp)).background(Color.White))
            } else if (isVideoMode) {
                Box(Modifier.size(26.dp).clip(CircleShape).background(VcamOnLavender))
            } else {
                Box(
                    Modifier
                        .size(innerDiameter - 6.dp)
                        .clip(CircleShape)
                        .border(1.5.dp, Color.White.copy(alpha = 0.55f), CircleShape)
                )
            }
        }
    }
}

@Composable
fun LabeledSliderRow(
    label: String,
    valueText: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    modifier: Modifier = Modifier,
    steps: Int = 0,
    onChange: (Float) -> Unit
) {
    Column(modifier = modifier.fillMaxWidth().padding(vertical = 2.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurface, modifier = Modifier.weight(1f))
            Text(valueText, style = MaterialTheme.typography.labelMedium, color = VcamLavender, fontWeight = FontWeight.SemiBold)
        }
        androidx.compose.material3.Slider(
            value = value.coerceIn(range.start, range.endInclusive),
            onValueChange = onChange,
            valueRange = range,
            steps = steps,
            modifier = Modifier.fillMaxWidth().height(34.dp)
        )
    }
}

fun formatExposure(ns: Long?): String {
    if (ns == null || ns <= 0) return "—"
    val s = ns / 1_000_000_000.0
    return if (s >= 0.5) String.format(Locale.US, "%.1fs", s)
    else "1/${(1.0 / s).toInt().coerceAtLeast(1)}s"
}

fun formatFocus(diopters: Float?): String {
    if (diopters == null) return "—"
    if (diopters <= 0.01f) return "∞"
    return String.format(Locale.US, "%.2fm", 1.0 / diopters)
}

fun formatEvSteps(ev: Float): String {
    val sign = if (ev > 0.01f) "+" else ""
    return "$sign${String.format(Locale.US, "%.1f", ev)} EV"
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text = text.uppercase(),
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = modifier.padding(top = 10.dp, bottom = 4.dp)
    )
}

@Composable
fun RowScope.WeightedSpacer() {
    Spacer(Modifier.weight(1f))
}

@Composable
fun SmallIconPillButton(icon: ImageVector, contentDescription: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val haptics = LocalHapticFeedback.current
    IconButton(
        onClick = {
            haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
            onClick()
        },
        modifier = modifier.size(40.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHigh.copy(alpha = 0.82f))
            .border(1.dp, VcamOutline.copy(alpha = 0.5f), CircleShape)
    ) {
        Icon(icon, contentDescription = contentDescription, tint = Color.White, modifier = Modifier.size(20.dp))
    }
}