package com.dwip.vcam.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

// Material 3 dark OLED palette tuned to the reference mockup.
val VcamBlack = Color(0xFF000000)
val VcamSurface = Color(0xFF0D0D10)
val VcamSurfaceHigh = Color(0xFF1B1B20)
val VcamSurfaceHigher = Color(0xFF25252C)
val VcamOutline = Color(0xFF3A3A44)
val VcamLavender = Color(0xFFD0BCFF)
val VcamLavenderDim = Color(0xFFB69DF8)
val VcamOnLavender = Color(0xFF381E72)
val VcamLavenderContainer = Color(0xFF4F378B)
val VcamMuted = Color(0xFF9E9AA8)
val VcamGood = Color(0xFF7CE38B)
val VcamWarn = Color(0xFFFFB86B)
val VcamDanger = Color(0xFFFF6B6B)

private val VcamColors = darkColorScheme(
    primary = VcamLavender,
    onPrimary = VcamOnLavender,
    primaryContainer = VcamLavenderContainer,
    onPrimaryContainer = Color(0xFFEADDFF),
    secondary = Color(0xFFCCC2DC),
    onSecondary = Color(0xFF332D41),
    secondaryContainer = Color(0xFF4A4458),
    onSecondaryContainer = Color(0xFFE8DEF8),
    tertiary = Color(0xFFEFB8C8),
    onTertiary = Color(0xFF492532),
    tertiaryContainer = Color(0xFF633B48),
    onTertiaryContainer = Color(0xFFFFD8E4),
    background = VcamBlack,
    onBackground = Color(0xFFE6E1E5),
    surface = VcamBlack,
    onSurface = Color(0xFFE6E1E5),
    surfaceVariant = Color(0xFF49454F),
    onSurfaceVariant = Color(0xFFCAC4D0),
    surfaceContainerLowest = Color(0xFF000000),
    surfaceContainerLow = Color(0xFF0C0C0F),
    surfaceContainer = Color(0xFF121216),
    surfaceContainerHigh = VcamSurfaceHigh,
    surfaceContainerHighest = VcamSurfaceHigher,
    outline = VcamOutline,
    outlineVariant = Color(0xFF2B2B33),
    error = VcamDanger,
    onError = Color(0xFF601410),
    scrim = Color(0xCC000000)
)

private val VcamTypography = Typography(
    displaySmall = TextStyle(fontSize = 30.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.5).sp),
    headlineMedium = TextStyle(fontSize = 24.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.2).sp),
    headlineSmall = TextStyle(fontSize = 20.sp, fontWeight = FontWeight.SemiBold),
    titleLarge = TextStyle(fontSize = 18.sp, fontWeight = FontWeight.SemiBold),
    titleMedium = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.1.sp),
    titleSmall = TextStyle(fontSize = 13.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.2.sp),
    bodyLarge = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.Normal),
    bodyMedium = TextStyle(fontSize = 13.sp, fontWeight = FontWeight.Normal),
    bodySmall = TextStyle(fontSize = 11.5.sp, fontWeight = FontWeight.Normal),
    labelLarge = TextStyle(fontSize = 13.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.2.sp),
    labelMedium = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.Medium, letterSpacing = 0.3.sp),
    labelSmall = TextStyle(fontSize = 10.5.sp, fontWeight = FontWeight.Medium, letterSpacing = 0.4.sp)
)

@Composable
fun VcamTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = VcamColors, typography = VcamTypography, content = content)
}
