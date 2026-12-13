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
    var autoSync by remember { mutableStateOf(AppConfig.autoSyncEnabled) }
    var intervalMinutes by remember { mutableIntStateOf((AppConfig.autoSyncIntervalMs / 60_000).toInt()) }
    var wifiOnly by remember { mutableStateOf(AppConfig.syncOnWifiOnly) }
    var persistentDownload by remember { mutableStateOf(AppConfig.persistentDownloadEnabled) }
    var forceKeepAlive by remember { mutableStateOf(AppConfig.forceKeepAliveEnabled) }

    val scope = rememberCoroutineScope()
    var saving by remember { mutableStateOf(false) }
    var rootPower by remember { mutableStateOf(SyncPowerPolicy.managed(context)) }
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
        notificationsEnabled = notifications.areNotificationsEnabled()
        channelEnabled = notifications.getNotificationChannel(SyncKeepAliveService.CHANNEL_ID)?.importance !=
            NotificationManager.IMPORTANCE_NONE
        ignoringBattery = SyncPowerPolicy.exempt(context)
        onPauseOrDispose {}
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("同步设置") },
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
                                val wantRoot = forceKeepAlive && rootPower
                                if (!SyncPowerPolicy.change(context.applicationContext, wantRoot)) {
                                    rootPower = SyncPowerPolicy.managed(context)
                                    Toast.makeText(context, "电池优化设置未生效，请检查 Root 授权后重试", Toast.LENGTH_LONG).show()
                                    return@launch
                                }
                                rootPower = SyncPowerPolicy.managed(context)
                                ignoringBattery = SyncPowerPolicy.exempt(context)
                                AppConfig.autoSyncEnabled = autoSync
                                AppConfig.autoSyncIntervalMs = intervalMinutes * 60_000L
                                AppConfig.syncOnWifiOnly = wifiOnly
                                AppConfig.persistentDownloadEnabled = persistentDownload
                                AppConfig.forceKeepAliveEnabled = forceKeepAlive
                                ConfigManager.save()
                                val loggedIn = Request.hasToken()
                                if (autoSync && loggedIn) {
                                    SyncEngine.start(context)
                                    SyncEngine.triggerCatchUp()
                                } else SyncEngine.stop()
                                if (forceKeepAlive && loggedIn) SyncKeepAliveService.start(context)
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
            Card(modifier = Modifier.fillMaxWidth()) {
                Column {
                    SettingsSwitchItem(
                        label = "启用自动同步",
                        checked = autoSync,
                        onCheckedChange = { autoSync = it }
                    )
                    HorizontalDivider(modifier = Modifier.padding(horizontal = 16.dp))
                    SettingsSwitchItem(
                        label = "仅 Wi-Fi 下同步",
                        subtitle = "移动网络下不触发自动同步",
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
                    subtitle = "实时服务运行时的补同步间隔",
                    value = intervalMinutes,
                    range = 1..60,
                    unit = " 分钟",
                    onValueChange = { intervalMinutes = it }
                )
            }

            // 强制保活
            HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
            Card(modifier = Modifier.fillMaxWidth()) {
                Column {
                    SettingsSwitchItem(
                        label = "后台保活",
                        subtitle = when {
                            running -> "实时服务运行中 · 通知栏查看网速和同步状态"
                            recovery -> "系统定时补同步已安排"
                            AppConfig.forceKeepAliveEnabled -> "实时服务已停止，保存设置可重新启动"
                            else -> "划掉最近任务后保持同步连接"
                        },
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
                        SettingsSwitchItem(
                            label = "Root 增强",
                            subtitle = if (ignoringBattery && !rootPower) "已有电池豁免，无需再次授权"
                                else "保存时请求 Root，仅为本应用设置电池豁免。关闭时撤销。",
                            checked = rootPower,
                            enabled = !saving && (!ignoringBattery || rootPower),
                            onCheckedChange = { rootPower = it }
                        )
                        if (autoSync) Text(
                            if (recovery) "系统补同步已安排 · 最短 ${maxOf(15, intervalMinutes)} 分钟"
                            else "系统补同步最短 15 分钟，实际时间由系统调度",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp)
                        )
                    }
                    if (forceKeepAlive && !ignoringBattery && !rootPower) {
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
                        ) { Text("加入电池优化白名单（当前未加入）", fontSize = 13.sp) }
                    } else if (forceKeepAlive && ignoringBattery) {
                        Text(
                            text = "已在电池优化白名单",
                            fontSize = 12.sp,
                            color = MaterialTheme.colorScheme.outline,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp)
                        )
                    }
                }
            }

            // 恢复下载队列使用应用自身存储，不需要探测 Root。
            HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
            Card(modifier = Modifier.fillMaxWidth()) {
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