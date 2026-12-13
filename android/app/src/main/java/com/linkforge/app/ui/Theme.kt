package com.linkforge.app.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

// Design tokens: warm ink background, forged-teal accent, amber for attention.
private val Ink = Color(0xFF0E1113)
private val Panel = Color(0xFF161B1E)
private val PanelHigh = Color(0xFF1E2529)
private val Forge = Color(0xFF4FD1C5)
private val ForgeDeep = Color(0xFF06201D)
private val Amber = Color(0xFFF0B429)
private val Paper = Color(0xFFECF1F2)
private val Muted = Color(0xFF93A1A6)
private val Danger = Color(0xFFEF6F6C)

private val DarkScheme = darkColorScheme(
    primary = Forge,
    onPrimary = ForgeDeep,
    primaryContainer = Color(0xFF123B37),
    onPrimaryContainer = Forge,
    secondary = Amber,
    onSecondary = Color(0xFF2B1D00),
    background = Ink,
    onBackground = Paper,
    surface = Panel,
    onSurface = Paper,
    surfaceVariant = PanelHigh,
    onSurfaceVariant = Muted,
    error = Danger,
    onError = Color(0xFF2B0000),
    outline = Color(0xFF2C353A),
)

private val LightScheme = lightColorScheme(
    primary = Color(0xFF0F766E),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFCBEDE8),
    onPrimaryContainer = Color(0xFF04201D),
    secondary = Color(0xFF9A6700),
    onSecondary = Color.White,
    background = Color(0xFFF4F7F6),
    onBackground = Color(0xFF101413),
    surface = Color.White,
    onSurface = Color(0xFF101413),
    surfaceVariant = Color(0xFFE4EBE9),
    onSurfaceVariant = Color(0xFF4C5A57),
    error = Color(0xFFB3261E),
    onError = Color.White,
    outline = Color(0xFFC3CECB),
)

private val LinkForgeTypography = Typography(
    headlineLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 32.sp,
        lineHeight = 38.sp,
        letterSpacing = (-0.6).sp,
    ),
    headlineSmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.SemiBold,
        fontSize = 22.sp,
        lineHeight = 28.sp,
        letterSpacing = (-0.2).sp,
    ),
    titleLarge = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 18.sp,
        lineHeight = 24.sp,
    ),
    bodyMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 15.sp,
        lineHeight = 22.sp,
    ),
    bodySmall = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontSize = 13.sp,
        lineHeight = 19.sp,
    ),
    labelMedium = TextStyle(
        fontFamily = FontFamily.SansSerif,
        fontWeight = FontWeight.Medium,
        fontSize = 12.sp,
        letterSpacing = 0.4.sp,
    ),
)

@Composable
fun LinkForgeTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = if (isSystemInDarkTheme()) DarkScheme else LightScheme,
        typography = LinkForgeTypography,
        content = content,
    )
}
