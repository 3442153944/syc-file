package com.sunyuanling.filesync.ui.theme

import android.app.Activity
import android.content.Context
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat

object MobileLayout {
    val edge = 12.dp
    val gap = 8.dp
    val panel = 12.dp
    val navHeight = 60.dp
}

private enum class Appearance(val label: String) {
    SYSTEM("跟随系统"), LIGHT("浅色"), DARK("深色")
}

private val LocalAppearance = staticCompositionLocalOf<MutableState<Appearance>> {
    error("Appearance not provided")
}

@Composable
fun AppAppearance(content: @Composable () -> Unit) {
    val context = LocalContext.current
    val prefs = remember(context) { context.getSharedPreferences("appearance", Context.MODE_PRIVATE) }
    val mode = remember(prefs) {
        mutableStateOf(Appearance.entries.find { it.name == prefs.getString("mode", null) } ?: Appearance.SYSTEM)
    }
    val dark = when (mode.value) {
        Appearance.SYSTEM -> isSystemInDarkTheme()
        Appearance.LIGHT -> false
        Appearance.DARK -> true
    }
    SideEffect {
        val window = (context as? Activity)?.window ?: return@SideEffect
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
    }
    CompositionLocalProvider(LocalAppearance provides mode) {
        FileSyncTheme(darkTheme = dark, content = content)
    }
}

@Composable
fun ThemeChoice() {
    val context = LocalContext.current
    val mode = LocalAppearance.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("主题", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
        Appearance.entries.forEach { option ->
            FilterChip(selected = option == mode.value, onClick = {
                mode.value = option
                context.getSharedPreferences("appearance", Context.MODE_PRIVATE)
                    .edit().putString("mode", option.name).apply()
            }, label = { Text(option.label, style = MaterialTheme.typography.labelMedium) })
        }
    }
}
