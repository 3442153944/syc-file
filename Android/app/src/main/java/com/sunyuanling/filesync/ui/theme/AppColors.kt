package com.sunyuanling.filesync.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * 跨平台语义 Token（对应桌面端 V1.1 的 status/terminal/chart/fileType 色板）。
 * MaterialTheme.colorScheme 只表达 Material 角色；业务语义（成功/警告/终端/文件类型）走这里。
 */
@Immutable
data class StatusColors(
    val base: Color,
    val container: Color,
    val onContainer: Color,
    val border: Color,
)

@Immutable
data class AppColors(
    val textTitle: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textTertiary: Color,
    val textDisabled: Color,

    val success: StatusColors,
    val info: StatusColors,
    val warning: StatusColors,
    val error: StatusColors,
    val neutral: StatusColors,

    /** 连接测试终端：两种主题都使用深色终端，保证日志对比度稳定 */
    val terminalSurface: Color,
    val terminalText: Color,
    val terminalSuccess: Color,
    val terminalWarning: Color,
    val terminalError: Color,

    val chartCpu: Color,
    val chartMemory: Color,
    val chartDiskRead: Color,
    val chartDiskWrite: Color,
    val chartUpload: Color,
    val chartDownload: Color,

    val fileTypes: FileTypeColors,
) {
    /** 容量进度：<75% 主色，75–90% 警告，≥90% 错误（与桌面端 charts.ts 一致） */
    fun storageColor(percent: Float, primary: Color): Color = when {
        percent >= 0.9f -> error.base
        percent >= 0.75f -> warning.base
        else -> primary
    }
}

/** 文件类型图标色：属于内容标识色，不参与主题切换（桌面端同规则） */
@Immutable
data class FileTypeColors(
    val folder: Color = Color(0xFFC08A2E),
    val image: Color = Color(0xFF15803D),
    val video: Color = Color(0xFF7C3AED),
    val audio: Color = Color(0xFF8B5CF6),
    val pdf: Color = Color(0xFFC43D4B),
    val word: Color = Color(0xFF2F6FEB),
    val spreadsheet: Color = Color(0xFF0F766E),
    val powerpoint: Color = Color(0xFFE8792B),
    val archive: Color = Color(0xFFC08A2E),
    val code: Color = Color(0xFF2080A0),
    val text: Color = Color(0xFF6B7280),
    val executable: Color = Color(0xFF9B2C2C),
    val database: Color = Color(0xFF0F766E),
    val font: Color = Color(0xFF7C3AED),
    val model: Color = Color(0xFF8B5CF6),
    val fallback: Color = Color(0xFF8A8F99),
) {
    fun colorFor(isDirectory: Boolean, extension: String): Color {
        if (isDirectory) return folder
        return when (extension.lowercase()) {
            ".jpg", ".jpeg", ".png", ".gif", ".webp", ".bmp", ".svg", ".heic" -> image
            ".mp4", ".avi", ".mkv", ".mov", ".wmv", ".flv", ".webm" -> video
            ".mp3", ".wav", ".flac", ".aac", ".ogg", ".m4a" -> audio
            ".pdf" -> pdf
            ".doc", ".docx", ".rtf" -> word
            ".xls", ".xlsx", ".csv" -> spreadsheet
            ".ppt", ".pptx" -> powerpoint
            ".zip", ".rar", ".7z", ".tar", ".gz", ".bz2", ".xz" -> archive
            ".db", ".sqlite", ".sql" -> database
            ".ttf", ".otf", ".woff", ".woff2" -> font
            ".onnx", ".pt", ".pth", ".bin", ".safetensors" -> model
            ".txt", ".md", ".log" -> text
            ".exe", ".msi", ".apk", ".dmg", ".deb" -> executable
            ".py", ".java", ".kt", ".c", ".cpp", ".go", ".rs",
            ".js", ".ts", ".html", ".css", ".php", ".json", ".xml", ".yaml", ".yml" -> code
            else -> fallback
        }
    }
}

val LightAppColors = AppColors(
    textTitle = NeutralScaleLight.s900,
    textPrimary = NeutralScaleLight.s800,
    textSecondary = NeutralScaleLight.s600,
    textTertiary = NeutralScaleLight.s600,
    textDisabled = Color(0xFFB0BAC5),

    success = StatusColors(Color(0xFF15803D), Color(0xFFEDF7EF), Color(0xFF0B3D1F), Color(0xFFB8DFC3)),
    info = StatusColors(Color(0xFF2563B5), Color(0xFFEFF5FC), Color(0xFF10325F), Color(0xFFBDD4F1)),
    warning = StatusColors(Color(0xFFA16207), Color(0xFFFFF7E6), Color(0xFF4A2C00), Color(0xFFF0D49A)),
    error = StatusColors(Color(0xFFC43D4B), Color(0xFFFDF0F1), Color(0xFF5C1620), Color(0xFFF0BDC3)),
    neutral = StatusColors(Color(0xFF64748B), Color(0xFFF1F3F5), Color(0xFF243140), Color(0xFFDCE1E7)),

    terminalSurface = Color(0xFF0F1418),
    terminalText = Color(0xFF94A3B8),
    terminalSuccess = Color(0xFF69C995),
    terminalWarning = Color(0xFFE6B75C),
    terminalError = Color(0xFFF0808A),

    chartCpu = Color(0xFF3979C6),
    chartMemory = Color(0xFF8B6BC1),
    chartDiskRead = Color(0xFF159B91),
    chartDiskWrite = Color(0xFFD28B40),
    chartUpload = Color(0xFF64748B),
    chartDownload = Color(0xFF28A2CB),

    fileTypes = FileTypeColors(),
)

val DarkAppColors = AppColors(
    textTitle = NeutralScaleDark.s0,
    textPrimary = NeutralScaleDark.s50,
    textSecondary = NeutralScaleDark.s100,
    textTertiary = NeutralScaleDark.s200,
    textDisabled = NeutralScaleDark.s300,

    success = StatusColors(Color(0xFF69C995), Color(0xFF18352C), Color(0xFFA8E6C1), Color(0xFF285640)),
    info = StatusColors(Color(0xFF75AAEE), Color(0xFF192E46), Color(0xFFC6DDFA), Color(0xFF2D4C70)),
    warning = StatusColors(Color(0xFFE6B75C), Color(0xFF392E1B), Color(0xFFF6DCA6), Color(0xFF66502B)),
    error = StatusColors(Color(0xFFF0808A), Color(0xFF3D232B), Color(0xFFFFC9CE), Color(0xFF66353F)),
    neutral = StatusColors(Color(0xFF94A3B8), Color(0xFF252E39), Color(0xFFE2E8F0), Color(0xFF3B4756)),

    terminalSurface = Color(0xFF0F1418),
    terminalText = Color(0xFF94A3B8),
    terminalSuccess = Color(0xFF69C995),
    terminalWarning = Color(0xFFE6B75C),
    terminalError = Color(0xFFF0808A),

    chartCpu = Color(0xFF75AAEE),
    chartMemory = Color(0xFFB39AE8),
    chartDiskRead = Color(0xFF48C5BA),
    chartDiskWrite = Color(0xFFE6B06C),
    chartUpload = Color(0xFF94A3B8),
    chartDownload = Color(0xFF63C8E8),

    fileTypes = FileTypeColors(),
)

val LocalAppColors = staticCompositionLocalOf { LightAppColors }

object AppTheme {
    val colors: AppColors
        @Composable
        @ReadOnlyComposable
        get() = LocalAppColors.current
}
