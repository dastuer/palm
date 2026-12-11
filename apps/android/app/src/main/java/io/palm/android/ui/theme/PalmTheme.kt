package io.palm.android.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import io.palm.android.core.ThemeMode

@Immutable
data class PalmPalette(
    val isDark: Boolean,
    val canvas: Color,
    val trackpad: Color,
    val trackpadDot: Color,
    val surface: Color,
    val surfaceElevated: Color,
    val hairline: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textMuted: Color,
    val accent: Color,
    val accentSoft: Color,
    val success: Color,
    val warning: Color,
    val danger: Color,
)

val DarkPalmPalette = PalmPalette(
    isDark = true,
    canvas = Color(0xFF0A0B0E),
    trackpad = Color(0xFF111318),
    trackpadDot = Color(0x11FFFFFF),
    surface = Color(0xFF161920),
    surfaceElevated = Color(0xFF1E222C),
    hairline = Color(0x16FFFFFF),
    textPrimary = Color(0xFFF1F3F7),
    textSecondary = Color(0xFF9AA3B5),
    textMuted = Color(0xFF5D6677),
    accent = Color(0xFF3B82F6),
    accentSoft = Color(0x263B82F6),
    success = Color(0xFF22C55E),
    warning = Color(0xFFF59E0B),
    danger = Color(0xFFEF4444),
)

val LightPalmPalette = PalmPalette(
    isDark = false,
    canvas = Color(0xFFEEF0F4),
    trackpad = Color(0xFFFAFAFC),
    trackpadDot = Color(0x140F172A),
    surface = Color(0xFFFFFFFF),
    surfaceElevated = Color(0xFFE6EAF0),
    hairline = Color(0x180F172A),
    textPrimary = Color(0xFF111827),
    textSecondary = Color(0xFF5B6475),
    textMuted = Color(0xFF94A3B8),
    accent = Color(0xFF2563EB),
    accentSoft = Color(0x1F2563EB),
    success = Color(0xFF16A34A),
    warning = Color(0xFFD97706),
    danger = Color(0xFFDC2626),
)

val LocalPalmPalette = staticCompositionLocalOf { DarkPalmPalette }

@Composable
fun PalmTheme(
    themeMode: ThemeMode,
    content: @Composable () -> Unit,
) {
    val useDark = when (themeMode) {
        ThemeMode.SYSTEM -> isSystemInDarkTheme()
        ThemeMode.DARK -> true
        ThemeMode.LIGHT -> false
    }
    val palette = if (useDark) DarkPalmPalette else LightPalmPalette
    val colorScheme = if (useDark) {
        darkColorScheme(
            primary = palette.accent,
            onPrimary = Color.White,
            background = palette.canvas,
            onBackground = palette.textPrimary,
            surface = palette.surface,
            onSurface = palette.textPrimary,
            surfaceVariant = palette.surfaceElevated,
            onSurfaceVariant = palette.textSecondary,
            outline = palette.hairline,
            error = palette.danger,
        )
    } else {
        lightColorScheme(
            primary = palette.accent,
            onPrimary = Color.White,
            background = palette.canvas,
            onBackground = palette.textPrimary,
            surface = palette.surface,
            onSurface = palette.textPrimary,
            surfaceVariant = palette.surfaceElevated,
            onSurfaceVariant = palette.textSecondary,
            outline = palette.hairline,
            error = palette.danger,
        )
    }

    CompositionLocalProvider(LocalPalmPalette provides palette) {
        MaterialTheme(
            colorScheme = colorScheme,
            content = content,
        )
    }
}
