package com.linkforge.app.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// The same colours as the desktop window, so both sides look like one product.
private val Ink = Color(0xFF15181E)
private val Panel = Color(0xFF232832)
private val PanelHigh = Color(0xFF2C323E)
private val Blue = Color(0xFF8AB4FF)
private val BlueDeep = Color(0xFF0B1D3F)
private val Amber = Color(0xFFF0B429)
private val Paper = Color(0xFFF1F4F9)
private val Muted = Color(0xFFB4BDCC)
private val Danger = Color(0xFFFF9C9C)

private val DarkScheme = darkColorScheme(
    primary = Blue,
    onPrimary = BlueDeep,
    primaryContainer = Color(0xFF26395F),
    onPrimaryContainer = Blue,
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
    outline = Color(0xFF79849A),
)

private val LightScheme = lightColorScheme(
    primary = Color(0xFF1B5BD0),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFDDE8FC),
    onPrimaryContainer = Color(0xFF1B5BD0),
    secondary = Color(0xFF9A6700),
    onSecondary = Color.White,
    background = Color(0xFFEEF1F6),
    onBackground = Color(0xFF14181F),
    surface = Color.White,
    onSurface = Color(0xFF14181F),
    surfaceVariant = Color(0xFFE4E9F1),
    onSurfaceVariant = Color(0xFF4E5768),
    error = Color(0xFFB3261E),
    onError = Color.White,
    outline = Color(0xFF858E9F),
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
        fontSize = 14.sp,
        lineHeight = 20.sp,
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
        shapes = Shapes(medium = RoundedCornerShape(20.dp)),
        content = content,
    )
}
