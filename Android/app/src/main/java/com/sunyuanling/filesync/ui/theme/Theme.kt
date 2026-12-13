package com.sunyuanling.filesync.ui.theme

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.graphics.Color

// Material 3 角色 ↔ 桌面端 V1.1 语义 Token 的映射。
// 品牌色 = 深绿 #168568（浅色）/ #43BA98（深色），与桌面端保持同一套色卡。

private val LightColorScheme = lightColorScheme(
    primary = BrandScaleLight.s500,
    onPrimary = Color.White,
    primaryContainer = BrandScaleLight.s100,
    onPrimaryContainer = BrandScaleLight.s900,
    inversePrimary = BrandScaleLight.s300,

    secondary = NeutralScaleLight.s700,
    onSecondary = Color.White,
    secondaryContainer = BrandScaleLight.s50,
    onSecondaryContainer = BrandScaleLight.s900,

    tertiary = Color(0xFF2563B5),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFFEFF5FC),
    onTertiaryContainer = Color(0xFF1D4E91),

    error = Color(0xFFC43D4B),
    onError = Color.White,
    errorContainer = Color(0xFFFDF0F1),
    onErrorContainer = Color(0xFF5C1620),

    background = NeutralScaleLight.s100,
    onBackground = NeutralScaleLight.s900,
    surface = NeutralScaleLight.s0,
    onSurface = NeutralScaleLight.s900,
    surfaceVariant = NeutralScaleLight.s200,
    onSurfaceVariant = NeutralScaleLight.s700,
    surfaceTint = BrandScaleLight.s500,

    inverseSurface = NeutralScaleLight.s800,
    inverseOnSurface = NeutralScaleLight.s50,

    outline = NeutralScaleLight.s600,
    outlineVariant = NeutralScaleLight.s300,
    scrim = Color(0x66000000),

    surfaceBright = NeutralScaleLight.s0,
    surfaceDim = NeutralScaleLight.s300,
    surfaceContainerLowest = NeutralScaleLight.s0,
    surfaceContainerLow = NeutralScaleLight.s0,
    surfaceContainer = NeutralScaleLight.s100,
    surfaceContainerHigh = NeutralScaleLight.s200,
    surfaceContainerHighest = NeutralScaleLight.s50,
)

private val DarkColorScheme = darkColorScheme(
    primary = BrandScaleDark.s500,
    onPrimary = NeutralScaleDark.s900,
    primaryContainer = BrandScaleDark.s100,
    onPrimaryContainer = BrandScaleDark.s800,
    inversePrimary = BrandScaleLight.s500,

    secondary = NeutralScaleDark.s100,
    onSecondary = NeutralScaleDark.s900,
    secondaryContainer = Color(0xFF18352C),
    onSecondaryContainer = BrandScaleDark.s800,

    tertiary = Color(0xFF75AAEE),
    onTertiary = Color(0xFF0B2540),
    tertiaryContainer = Color(0xFF192E46),
    onTertiaryContainer = Color(0xFFC6DDFA),

    error = Color(0xFFF0808A),
    onError = Color(0xFF3D232B),
    errorContainer = Color(0xFF3D232B),
    onErrorContainer = Color(0xFFFFC9CE),

    background = NeutralScaleDark.s900,
    onBackground = NeutralScaleDark.s50,
    surface = NeutralScaleDark.s800,
    onSurface = NeutralScaleDark.s50,
    surfaceVariant = NeutralScaleDark.s500,
    onSurfaceVariant = NeutralScaleDark.s100,
    surfaceTint = BrandScaleDark.s500,

    inverseSurface = NeutralScaleDark.s50,
    inverseOnSurface = NeutralScaleDark.s900,

    outline = NeutralScaleDark.s100,
    outlineVariant = NeutralScaleDark.s500,
    scrim = Color(0x99000000),

    surfaceBright = NeutralScaleDark.s600,
    surfaceDim = Color(0xFF0D1218),
    surfaceContainerLowest = Color(0xFF0D1218),
    surfaceContainerLow = NeutralScaleDark.s800,
    surfaceContainer = NeutralScaleDark.s700,
    surfaceContainerHigh = NeutralScaleDark.s600,
    surfaceContainerHighest = NeutralScaleDark.s600,
)

/**
 * 应用主题。默认关闭动态取色（Material You），保证品牌色在两端一致；
 * 需要时可以传入 dynamicColor = true 或接到设置项。
 */
@Composable
fun FileSyncTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    dynamicColor: Boolean = false,
    content: @Composable () -> Unit
) {
    val colorScheme = when {
        dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val context = LocalContext.current
            if (darkTheme) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        }

        darkTheme -> DarkColorScheme
        else -> LightColorScheme
    }

    val appColors = if (darkTheme) DarkAppColors else LightAppColors

    CompositionLocalProvider(LocalAppColors provides appColors) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = Typography,
            shapes = Shapes,
            content = content
        )
    }
}
