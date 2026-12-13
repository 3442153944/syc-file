package com.sunyuanling.filesync.ui.screen

import androidx.compose.ui.graphics.vector.ImageVector
import com.sunyuanling.filesync.router.*
import com.sunyuanling.filesync.ui.theme.MobileLayout
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.network.Response
import com.sunyuanling.filesync.ui.viewModel.sync.SyncListViewModel
import com.sunyuanling.filesync.ui.viewModel.files.ActiveDiskViewModel
import kotlinx.serialization.json.*
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavController
import com.sunyuanling.filesync.ui.components.preview.FileThumbnail
import com.sunyuanling.filesync.ui.theme.AppTheme
import com.sunyuanling.filesync.ui.viewModel.home.DevicesViewModel
import com.sunyuanling.filesync.ui.viewModel.home.RecentFilesViewModel
import com.sunyuanling.filesync.ui.viewModel.home.ServerStatus
import com.sunyuanling.filesync.ui.viewModel.home.SyncStatusViewModel
import kotlin.math.roundToInt

private fun formatFileSize(bytes: Long): String = when {
    bytes < 1024 -> "$bytes B"
    bytes < 1024 * 1024 -> "%.1f KB".format(bytes / 1024.0)
    bytes < 1024 * 1024 * 1024 -> "%.1f MB".format(bytes / (1024.0 * 1024))
    else -> "%.2f GB".format(bytes / (1024.0 * 1024 * 1024))
}

@Composable
fun HomeScreen(
    navController: NavController,
    modifier: Modifier = Modifier,
    tasksVM: SyncListViewModel = viewModel(),
    devicesVM: DevicesViewModel = viewModel(),
    recentFilesVM: RecentFilesViewModel = viewModel(),
    syncVM: SyncStatusViewModel = viewModel()
) {
    val online by devicesVM.onlineCount.collectAsState()
    val loading by recentFilesVM.loading.collectAsState()
    val recent by recentFilesVM.files.collectAsState()
    val tasks by tasksVM.uiState.collectAsState()
    val server by syncVM.serverStatus.collectAsState()
    val colors = MaterialTheme.colorScheme
    val quota by com.sunyuanling.filesync.ui.viewModel.files.sharedUpload(navController).space.collectAsState()
    LaunchedEffect(Unit) {
        tasksVM.refresh()
    }
    val status = when (server) {
        ServerStatus.Online -> "服务在线" to colors.primary
        ServerStatus.Checking -> "连接中" to colors.onSurfaceVariant
        ServerStatus.Offline -> "连接异常" to colors.error
    }
    val date = remember { SimpleDateFormat("MM-dd HH:mm", Locale.getDefault()) }
    LazyColumn(modifier.fillMaxSize(), contentPadding = PaddingValues(MobileLayout.edge, 4.dp),
        verticalArrangement = Arrangement.spacedBy(MobileLayout.gap)) {
        item {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("概览", style = MaterialTheme.typography.titleLarge)
                Spacer(Modifier.width(8.dp))
                Text("●  " + status.first, color = status.second, style = MaterialTheme.typography.bodySmall)
                Spacer(Modifier.weight(1f))
                IconButton({ navController.navigate(FileSearchDestination) }) { Icon(Icons.Default.Search, "搜索文件") }
                IconButton({ navController.navigate(SettingsDestination) }) { Icon(Icons.Default.Settings, "设置") }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilledTonalButton({ navController.navigate(QuickShareDestination) }, Modifier.weight(1f)) {
                    Icon(Icons.Default.Share, null, Modifier.size(17.dp))
                    Text("  快捷分享")
                }
                Button({ navController.navigate(FileUploadDestination) }, Modifier.weight(1f)) {
                    Icon(Icons.Default.UploadFile, null, Modifier.size(18.dp))
                    Text("  上传文件")
                }
            }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(MobileLayout.gap)) {
                Metric("我的存储", quota?.let { formatFileSize(it.usedBytes) } ?: "—",
                    Icons.Default.Storage, quota?.quotaBytes?.takeIf { it > 0 }?.let { "/ " + formatFileSize(it) }.orEmpty()) {
                    navController.navigate(FileUploadDestination)
                }
                Metric("在线设备", online.toString(), Icons.Default.Devices, "台") {
                    navController.navigate(MonitorListDestination)
                }
            }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(MobileLayout.gap)) {
                val loaded = !tasks.loading && tasks.error == null
                Metric("待同步任务", if (loaded) tasks.pendingTasks.size.toString() else "—", Icons.Default.Sync) {
                    navController.navigate(SyncListDestination)
                }
                Metric("待处理冲突", if (loaded) tasks.conflicts.size.toString() else "—", Icons.Default.ReportProblem) {
                    navController.navigate(SyncListDestination)
                }
            }
        }
        item { Resources { navController.navigate(MonitorDestination) } }
        item {
            Panel {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("最近活动", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                    TextButton({ navController.navigate(TransferDestination) }) { Text("传输列表  ›") }
                }
                if (recent.isEmpty()) Text(if (loading) "正在读取下载记录…" else "暂无下载记录", color = colors.onSurfaceVariant, modifier = Modifier.padding(bottom = 12.dp))
                recent.forEach { file ->
                    HorizontalDivider()
                    Row(Modifier.fillMaxWidth().clickable {
                        if (file.path.isBlank()) navController.navigate(TransferDestination)
                        else navController.navigate(PreviewDestination(file.path, file.name, file.size, file.name.substringAfterLast('.', "")))
                    }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        FileThumbnail(file.path, file.name, file.size, thumbSize = 32.dp) {
                            Icon(Icons.AutoMirrored.Filled.InsertDriveFile, null, tint = colors.primary)
                        }
                        Column(Modifier.weight(1f)) {
                            Text(file.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            val time = if (file.lastModified > 0) "  ·  " + date.format(Date(file.lastModified)) else ""
                            Text(formatFileSize(file.size) + time, style = MaterialTheme.typography.bodySmall, color = colors.onSurfaceVariant)
                        }
                        val label = when (file.status) {
                            "completed" -> "下载完成"
                            "failed" -> "下载失败"
                            "downloading", "pending", "unconfirmed" -> "未确认"
                            "cancelled" -> "已取消"
                            else -> "下载"
                        }
                        Text(label, style = MaterialTheme.typography.bodySmall,
                            color = when (file.status) { "completed" -> colors.primary; "failed" -> colors.error; else -> colors.onSurfaceVariant })
                    }
                }
            }
        }
    }
}

@Composable
private fun Panel(content: @Composable ColumnScope.() -> Unit) {
    Surface(Modifier.fillMaxWidth(), shape = MaterialTheme.shapes.medium,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)) {
        Column(Modifier.padding(horizontal = MobileLayout.panel), content = content)
    }
}

@Composable
private fun RowScope.Metric(title: String, value: String, icon: ImageVector, note: String = "", click: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Surface(onClick = click, modifier = Modifier.weight(1f), shape = MaterialTheme.shapes.medium,
        border = BorderStroke(1.dp, colors.outlineVariant)) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 9.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f), color = colors.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
                Icon(icon, null, Modifier.size(17.dp), tint = colors.primary)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Text(value, style = MaterialTheme.typography.titleLarge)
                if (note.isNotBlank()) Text(note, style = MaterialTheme.typography.labelSmall, color = colors.onSurfaceVariant)
            }
        }
    }
}

@Composable
internal fun Resources(disksVM: ActiveDiskViewModel = viewModel(), more: (() -> Unit)? = null) {
    val disks by disksVM.diskData.collectAsState()
    var snapshot by remember { mutableStateOf<JsonObject?>(null) }
    var refresh by remember { mutableIntStateOf(0) }
    LaunchedEffect(refresh) {
        if (refresh > 0) disksVM.loadDisks()
        snapshot = Request.getSuspend<Response<JsonObject>>("/monitor/system").getOrNull()?.data
    }
    Panel {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("服务器资源", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
            if (more != null) TextButton(more) { Text("详细监控  ›") }
            else IconButton({ refresh++ }) { Icon(Icons.Default.Refresh, "刷新资源") }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            for ((key, label) in listOf("cpu" to "CPU", "memory" to "内存")) {
                val usage = snapshot?.get(key)?.jsonObject?.get("used_percent")?.jsonPrimitive?.doubleOrNull
                Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                    Text(label, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(usage?.let { "%.1f%%".format(it) } ?: "—", style = MaterialTheme.typography.titleMedium)
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        disks?.allowedDisks?.forEach { disk ->
            val part = (disk.usedPercent / 100).toFloat().coerceIn(0f, 1f)
            Row(Modifier.heightIn(min = 23.dp), verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(disk.path, Modifier.widthIn(max = 76.dp), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall)
                Box(Modifier.weight(1f).height(4.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceVariant)) {
                    Box(Modifier.fillMaxHeight().fillMaxWidth(part).background(AppTheme.colors.storageColor(part, MaterialTheme.colorScheme.primary)))
                }
                Text(formatFileSize(disk.used) + " / " + formatFileSize(disk.total), style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("${disk.usedPercent.roundToInt()}%", Modifier.width(34.dp), style = MaterialTheme.typography.bodySmall)
            }
        }
        Spacer(Modifier.height(10.dp))
    }
}
