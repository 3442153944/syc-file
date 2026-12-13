package com.sunyuanling.filesync.ui.components.serverSetting

import android.app.NotificationManager
import android.content.Intent
import android.net.Uri
import android.os.PowerManager
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.navigation.NavController
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.service.BackgroundMode
import com.sunyuanling.filesync.service.RootKeepAlive
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.RadioButton
import androidx.compose.material3.CardDefaults
import androidx.compose.ui.Alignment
import androidx.compose.ui.semantics.Role
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import com.sunyuanling.filesync.service.SyncKeepAliveService
import com.sunyuanling.filesync.service.SyncPowerPolicy
import com.sunyuanling.filesync.sync.SyncEngine
import com.sunyuanling.filesync.network.Request
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.collectAsState
import androidx.lifecycle.compose.LifecycleResumeEffect
import kotlinx.coroutines.launch
import android.widget.Toast

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncSettingsScreen(navController: NavController) {
    val context = LocalContext.current
    var autoSync by rememberSaveable { mutableStateOf(AppConfig.autoSyncEnabled) }
    var intervalMinutes by rememberSaveable { mutableIntStateOf((AppConfig.autoSyncIntervalMs / 60_000).toInt()) }
    var wifiOnly by rememberSaveable { mutableStateOf(AppConfig.syncOnWifiOnly) }
    var persistentDownload by rememberSaveable { mutableStateOf(AppConfig.persistentDownloadEnabled) }
    var forceKeepAlive by rememberSaveable { mutableStateOf(AppConfig.forceKeepAliveEnabled) }

    val scope = rememberCoroutineScope()
    var saving by remember { mutableStateOf(false) }
    var savedMode by remember { mutableStateOf(BackgroundMode.read(context)) }
    var mode by rememberSaveable { mutableStateOf(savedMode) }
    var managerAvailable by remember { mutableStateOf(false) }
    fun managerIntent() = context.packageManager.getLaunchIntentForPackage(BackgroundMode.MANAGER)
    fun openManager(intent: Intent?) {
        if (intent == null || runCatching { context.startActivity(intent) }.isFailure) {
            Toast.makeText(context, "无法打开管理器，请在 KernelSU 中手动管理模块", Toast.LENGTH_LONG).show()
        }
    }
    val moduleName = "FileSync-Settings.zip"
    val exportZip = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) scope.launch {
            val saved = withContext(Dispatchers.IO) {
                runCatching {
                    context.assets.open(moduleName).use { input ->
                        checkNotNull(context.contentResolver.openOutputStream(uri, "wt")).use { input.copyTo(it) }
                    }
                }.isSuccess
            }
            Toast.makeText(context, if (saved) "设置模块已导出" else "保存失败，请检查存储空间", Toast.LENGTH_SHORT).show()
        }
    }
    fun importModule() {
        scope.launch {
            val uri = withContext(Dispatchers.IO) {
                runCatching {
                    val file = File(context.cacheDir, "settings_module/$moduleName")
                    file.parentFile?.mkdirs()
                    context.assets.open(moduleName).use { input -> file.outputStream().use { input.copyTo(it) } }
                    FileProvider.getUriForFile(context, context.packageName + ".fileprovider", file)
                }.getOrNull()
            }
            if (uri == null) Toast.makeText(context, "无法准备模块，请尝试导出 ZIP", Toast.LENGTH_SHORT).show()
            else openManager(Intent(Intent.ACTION_VIEW).setPackage(BackgroundMode.MANAGER)
                .setDataAndType(uri, "application/zip").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
        }
    }
    val paused by RootKeepAlive.paused.collectAsState()
    val running by SyncKeepAliveService.running.collectAsState()
    val recovery by SyncKeepAliveService.recovery.collectAsState()

    // 是否已在电池优化白名单
    val powerManager = remember { context.getSystemService(PowerManager::class.java) }
    var ignoringBattery by remember {
        mutableStateOf(powerManager?.isIgnoringBatteryOptimizations(context.packageName) == true)
    }

    val notifications = remember { context.getSystemService(NotificationManager::class.java) }
    var notificationsEnabled by remember { mutableStateOf(true) }
    var channelEnabled by remember { mutableStateOf(true) }
    LifecycleResumeEffect(Unit) {
        managerAvailable = managerIntent() != null
        notificationsEnabled = notifications.areNotificationsEnabled()
        channelEnabled = notifications.getNotificationChannel(SyncKeepAliveService.CHANNEL_ID)?.importance !=
            NotificationManager.IMPORTANCE_NONE
        ignoringBattery = SyncPowerPolicy.exempt(context)
        onPauseOrDispose {}
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("后台运行与同步", style = MaterialTheme.typography.titleMedium) },
                navigationIcon = {
                    IconButton(onClick = { navController.navigateUp() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回")
                    }
                },
                actions = {
                    TextButton(enabled = !saving, onClick = {
                        saving = true
                        scope.launch {
                            try {
                                val app = context.applicationContext
                                val target = if (forceKeepAlive) mode else BackgroundMode.STANDARD
                                if (!BackgroundMode.save(app, target)) {
                                    ignoringBattery = SyncPowerPolicy.exempt(context)
                                    val message = if (target == BackgroundMode.ROOT) "无法设置电池豁免，请检查 Root 授权"
                                        else "无法保存，请检查原有电池豁免是否已撤销"
                                    Toast.makeText(context, message, Toast.LENGTH_LONG).show()
                                    return@launch
                                }
                                val oldAuto = AppConfig.autoSyncEnabled
                                val oldInterval = AppConfig.autoSyncIntervalMs
                                val oldWifi = AppConfig.syncOnWifiOnly
                                val oldDownloads = AppConfig.persistentDownloadEnabled
                                val oldKeep = AppConfig.forceKeepAliveEnabled
                                ignoringBattery = SyncPowerPolicy.exempt(context)
                                AppConfig.autoSyncEnabled = autoSync
                                AppConfig.autoSyncIntervalMs = intervalMinutes * 60_000L
                                AppConfig.syncOnWifiOnly = wifiOnly
                                AppConfig.persistentDownloadEnabled = persistentDownload
                                AppConfig.forceKeepAliveEnabled = forceKeepAlive
                                try {
                                    ConfigManager.save()
                                } catch (e: Exception) {
                                    AppConfig.autoSyncEnabled = oldAuto
                                    AppConfig.autoSyncIntervalMs = oldInterval
                                    AppConfig.syncOnWifiOnly = oldWifi
                                    AppConfig.persistentDownloadEnabled = oldDownloads
                                    AppConfig.forceKeepAliveEnabled = oldKeep
                                    val restored = BackgroundMode.save(app, savedMode)
                                    ignoringBattery = SyncPowerPolicy.exempt(context)
                                    savedMode = BackgroundMode.read(context)
                                    Toast.makeText(context, if (restored) "保存失败，已恢复原设置"
                                        else "保存失败，请检查电池豁免和运行模式", Toast.LENGTH_LONG).show()
                                    return@launch
                                }
                                savedMode = target
                                mode = target
                                val loggedIn = Request.hasToken()
                                if (autoSync && loggedIn) {
                                    SyncEngine.start(context)
                                    SyncEngine.triggerCatchUp()
                                } else SyncEngine.stop()
                                if (forceKeepAlive && loggedIn) {
                                    if (!oldKeep) SyncKeepAliveService.resume(context) else SyncKeepAliveService.start(context)
                                    SyncKeepAliveService.refresh(context)
                                }
                                else SyncKeepAliveService.stop(context)
                                Toast.makeText(context, "同步设置已保存", Toast.LENGTH_SHORT).show()
                            } catch (_: java.io.IOException) {
                                Toast.makeText(context, "无法保存设置，请检查存储权限", Toast.LENGTH_LONG).show()
                            } finally { saving = false }
                        }
                    }) { Text(if (saving) "保存中" else "保存") }
                }
            )
        }
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .padding(16.dp)
                .verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            val colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface)
            val service = when {
                paused && forceKeepAlive -> "已手动暂停"
                running -> "服务运行中"
                recovery -> "等待补同步"
                else -> "服务已停止"
            }
            val battery = if (ignoringBattery) "电池已豁免" else "电池未豁免"
            val pending = forceKeepAlive != AppConfig.forceKeepAliveEnabled || forceKeepAlive && mode != savedMode
            val current = if (AppConfig.forceKeepAliveEnabled) savedMode.label else "已关闭"
            Card(modifier = Modifier.fillMaxWidth(), colors = colors) {
                Column {
                    SettingsSwitchItem(
                        label = "后台运行",
                        subtitle = if (pending) "当前$current · 更改待保存" else "$service · $battery",
                        enabled = !saving,
                        checked = forceKeepAlive,
                        onCheckedChange = { forceKeepAlive = it }
                    )
                    if (forceKeepAlive && (!notificationsEnabled || !channelEnabled)) {
                        TextButton(onClick = {
                            val intent = if (!notificationsEnabled) Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                            else Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                                .putExtra(Settings.EXTRA_CHANNEL_ID, SyncKeepAliveService.CHANNEL_ID)
                            context.startActivity(intent.putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
                        }) { Text("通知已关闭，前往系统设置开启") }
                    }
                    if (forceKeepAlive) {
                        HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                        Column(Modifier.selectableGroup()) {
                            BackgroundMode.entries.forEach { option ->
                                val selected = option == mode
                                Row(
                                    Modifier.fillMaxWidth().selectable(selected, enabled = !saving,
                                        role = Role.RadioButton, onClick = { mode = option })
                                        .padding(horizontal = 16.dp, vertical = 10.dp),
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Column(Modifier.weight(1f)) {
                                        Text(option.label, style = MaterialTheme.typography.titleSmall,
                                            color = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface)
                                        Text(when (option) {
                                            BackgroundMode.STANDARD -> "前台服务与定时补同步"
                                            BackgroundMode.ROOT -> "仅管理 FileSync 的电池优化豁免"
                                            BackgroundMode.EXTERNAL -> if (managerAvailable) "标准服务 · 管理器内手动打开设置" else "标准服务 · 可导出设置模块"
                                        }, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                    RadioButton(selected = selected, onClick = null, enabled = !saving)
                                }
                            }
                        }
                        if (mode == BackgroundMode.EXTERNAL) {
                            Row(Modifier.padding(horizontal = 8.dp)) {
                                if (managerAvailable) TextButton(enabled = !saving, onClick = { importModule() }) {
                                    Text("导入设置模块")
                                }
                                TextButton(enabled = !saving, onClick = {
                                    runCatching { exportZip.launch(moduleName) }.onFailure {
                                        Toast.makeText(context, "无法打开文件选择器", Toast.LENGTH_SHORT).show()
                                    }
                                }) { Text("导出 ZIP") }
                                if (managerAvailable) TextButton(enabled = !saving, onClick = { openManager(managerIntent()) }) {
                                    Text("管理器")
                                }
                            }
                        }
                        if (AppConfig.forceKeepAliveEnabled && (running || recovery || paused)) {
                            HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                            TextButton(enabled = !saving, onClick = {
                                if (paused) scope.launch {
                                    if (Request.hasToken()) SyncKeepAliveService.resume(context)
                                    else Toast.makeText(context, "请先登录", Toast.LENGTH_SHORT).show()
                                } else SyncKeepAliveService.stop(context, manual = true)
                            }, modifier = Modifier.padding(horizontal = 8.dp)) {
                                Text(if (paused) "恢复后台运行" else "暂停后台运行",
                                    color = if (paused) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error)
                            }
                        }
                    }
                    if (forceKeepAlive && !ignoringBattery && mode == BackgroundMode.STANDARD) {
                        HorizontalDivider(modifier = Modifier.padding(horizontal = 16.dp))
                        TextButton(
                            onClick = {
                                try {
                                    context.startActivity(
                                        Intent(
                                            Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                                            Uri.parse("package:${context.packageName}")
                                        )
                                    )
                                } catch (_: Exception) {
                                    // 个别 ROM 不支持该 action，退回电池优化总列表
                                    runCatching {
                                        context.startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
                                    }
                                }
                                ignoringBattery =
                                    powerManager?.isIgnoringBatteryOptimizations(context.packageName) == true
                            },
                            modifier = Modifier.padding(horizontal = 8.dp)
                        ) { Text("申请电池豁免", fontSize = 13.sp) }
                    }
                }
            }

            Card(modifier = Modifier.fillMaxWidth(), colors = colors) {
                Column {
                    SettingsSwitchItem(
                        label = "启用自动同步",
                        checked = autoSync,
                        onCheckedChange = { autoSync = it }
                    )
                    HorizontalDivider(modifier = Modifier.padding(horizontal = 16.dp))
                    SettingsSwitchItem(
                        label = "仅 Wi-Fi 下同步",
                        checked = wifiOnly,
                        onCheckedChange = { wifiOnly = it },
                        enabled = autoSync
                    )
                }
            }
            // 同步间隔（仅自动同步开启时可调）
            if (autoSync) {
                SettingsSliderItem(
                    label = "同步间隔",
                    subtitle = "前台服务运行时生效",
                    value = intervalMinutes,
                    range = 1..60,
                    unit = " 分钟",
                    onValueChange = { intervalMinutes = it }
                )
            }

            // 恢复下载队列使用应用自身存储，不需要探测 Root。
            Card(modifier = Modifier.fillMaxWidth(), colors = colors) {
                Column {
                    SettingsSwitchItem(
                        label = "恢复未完成下载",
                        subtitle = "重新打开应用后恢复下载队列",
                        checked = persistentDownload,
                        onCheckedChange = { persistentDownload = it }
                    )
                }
            }
        }
    }
}
