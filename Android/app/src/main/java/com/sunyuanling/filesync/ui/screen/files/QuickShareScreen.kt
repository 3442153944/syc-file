package com.sunyuanling.filesync.ui.screen.files

import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.material.icons.filled.*
import com.sunyuanling.filesync.ui.viewModel.user.UserStore
import com.sunyuanling.filesync.util.formatFileSize
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import com.sunyuanling.filesync.AppConfig
import com.sunyuanling.filesync.network.Request
import com.sunyuanling.filesync.service.QuickShareService
import com.sunyuanling.filesync.share.*
import kotlinx.coroutines.launch
import kotlinx.serialization.json.*

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QuickShareScreen(onTransfers: () -> Unit, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val tasks = visibleQuickTasks()
    var showHistory by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(false) }
    val listState = androidx.compose.foundation.lazy.rememberLazyListState()
    LaunchedEffect(tasks.firstOrNull()?.id, showHistory) {
        if (!showHistory) listState.scrollToItem(0)
    }
    val message by QuickShareController.message.collectAsState()
    var history by remember { mutableStateOf<List<ShareLink>>(emptyList()) }
    var page by remember { mutableIntStateOf(1) }
    var total by remember { mutableLongStateOf(0L) }
    var error by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var autoCopy by remember { mutableStateOf(QuickShareController.autoCopy) }
    var onlyQuick by remember { mutableStateOf(true) }
    var revoke by remember { mutableStateOf<ShareLink?>(null) }
    val overlay by QuickShareService.overlay.collectAsState()
    suspend fun api() = ShareTransport(AppConfig.getBaseUrl(), Request.getToken() ?: error("请先登录"), Request.deviceId())
    suspend fun refresh() {
        busy = true
        try {
            QuickShareController.account()
            val data = api().post("/file/share-link/list", buildJsonObject { put("pageNum", page); put("pageSize", 20) })
            val result = Request.json.decodeFromJsonElement<SharePage>(data)
            history = result.list.orEmpty(); total = result.total; error = ""
        } catch (e: Exception) { error = e.message ?: "加载失败" } finally { busy = false }
    }
    LaunchedEffect(page, showHistory) {
        if (showHistory) { listState.scrollToItem(0); refresh() }
        else if (UserStore.current == null) runCatching { QuickShareController.account() }.onFailure { error = "请检查登录状态" }
    }
    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(message) {
        if (message.isNotBlank()) {
            try { snackbar.showSnackbar(message) } finally { QuickShareController.consume(message) }
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) scope.launch {
            try {
                QuickShareService.enqueue(context, uris)
            } catch (e: Exception) { error = e.message ?: "导入失败" }
        }
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (Settings.canDrawOverlays(context)) QuickShareService.start(context, true)
        else error = "未授予悬浮窗权限，仍可选择文件或通过系统分享发送"
    }
    Scaffold(snackbarHost = { SnackbarHost(snackbar) }, topBar = {
        TopAppBar(title = { Text("快传", style = MaterialTheme.typography.titleMedium) }, navigationIcon = {
            IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "返回") }
        }, actions = {
            TextButton(onClick = onTransfers) { Icon(Icons.Default.SwapVert, null); Text("传输列表") }
        })
    }) { padding ->
        Column(Modifier.fillMaxSize().padding(padding).padding(horizontal = 12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { picker.launch(arrayOf("*/*")) }, modifier = Modifier.weight(1f)) {
                    Icon(Icons.Default.Add, null); Text("选择文件")
                }
                OutlinedButton(modifier = Modifier.weight(1f), onClick = {
                    if (overlay) QuickShareService.hideOverlay(context)
                    else if (Settings.canDrawOverlays(context)) QuickShareService.start(context, true)
                    else permission.launch(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${context.packageName}")))
                }) { Text(if (overlay) "关闭悬浮窗" else "开启悬浮窗") }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("自动复制链接", Modifier.weight(1f))
                Switch(autoCopy, { autoCopy = it; QuickShareController.autoCopy = it })
            }
            TabRow(selectedTabIndex = if (showHistory) 1 else 0) {
                Tab(!showHistory, { showHistory = false }, text = { Text("快传队列 · ${tasks.size}") })
                Tab(showHistory, { showHistory = true }, text = { Text("分享历史") })
            }
            LazyColumn(Modifier.weight(1f), state = listState, verticalArrangement = Arrangement.spacedBy(8.dp),
                contentPadding = PaddingValues(vertical = 8.dp)) {
                if (error.isNotBlank()) item { Text(error, color = MaterialTheme.colorScheme.error) }
                if (!showHistory) {
                    if (tasks.isEmpty()) item { Text("暂无快传任务", color = MaterialTheme.colorScheme.onSurfaceVariant) }
                    items(tasks, key = { it.id }) { QuickTaskRow(it) }
                    return@LazyColumn
                }
                item {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Row { FilterChip(onlyQuick, { onlyQuick = true }, { Text("快传") }); Spacer(Modifier.width(8.dp))
                            FilterChip(!onlyQuick, { onlyQuick = false }, { Text("全部分享") }) }
                        TextButton(enabled = !busy, onClick = { scope.launch { refresh() } }) { Text(if (busy) "加载中" else "刷新") }
                    }

                }
                items(history.filter { !onlyQuick || it.is_quick_share }, key = { "history-${it.share_code}" }) { link ->
                    OutlinedCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp)) {
                            Text(link.file_name, style = MaterialTheme.typography.titleSmall)
                            Text("${if (link.is_quick_share) "快传" else "普通分享"} · ${if (link.active) "有效" else if (link.status == 2) "已撤销" else "已过期"}")
                            Text("到期：${link.expire_time}", style = MaterialTheme.typography.bodySmall)
                            Row {
                                TextButton(enabled = link.active, onClick = { QuickShareController.copy(link.url(AppConfig.getBaseUrl())) }) { Text("复制链接") }
                                TextButton(enabled = link.active, onClick = { revoke = link }) { Text("撤销") }
                            }
                        }
                    }
                }
                item {
                    Row {
                        TextButton(enabled = page > 1 && !busy, onClick = { page-- }) { Text("上一页") }
                        Text("第 $page 页 / 共 $total 条", Modifier.padding(12.dp))
                        TextButton(enabled = page * 20 < total && !busy, onClick = { page++ }) { Text("下一页") }
                    }
                }
            }
        }
    }
    revoke?.let { link -> AlertDialog(onDismissRequest = { revoke = null }, title = { Text("撤销分享") },
        text = { Text("撤销“${link.file_name}”后，链接立即失效。") },
        confirmButton = { TextButton(onClick = { revoke = null; scope.launch {
            try { api().post("/file/share-link/revoke", buildJsonObject { put("share_code", link.share_code) }); QuickShareController.markRevoked(link.share_code); refresh() }
            catch (e: Exception) { error = e.message ?: "撤销失败" }
        } }) { Text("撤销") } }, dismissButton = { TextButton(onClick = { revoke = null }) { Text("保留") } }) }
}

@Composable
fun visibleQuickTasks(): List<ShareTask> {
    val tasks by QuickShareController.tasks.collectAsState()
    val user by UserStore.userInfo.collectAsState()
    val owner = user?.id?.toLong() ?: return emptyList()
    val realm = AppConfig.getConfiguredBaseUrl()
    return remember(tasks, owner, realm) {
        tasks.asReversed().filter { it.owner == owner && it.realm == realm }.sortedBy { !it.running }
    }
}

@Composable
fun QuickTaskRow(task: ShareTask) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val staging = task.state == "正在暂存"
    val percent = task.percent
    val result = task.result
    val phase = when {
        result?.status == 2 -> "已撤销"
        result != null && result.expire_time.isNotBlank() && !result.active -> "已过期"
        staging -> "暂存中"
        task.state == "上传中" && percent == 100 -> "校验中"
        else -> task.state
    }
    OutlinedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(task.name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                    style = MaterialTheme.typography.titleSmall)
                Spacer(Modifier.width(8.dp))
                Text(phase, style = MaterialTheme.typography.labelMedium,
                    color = if (task.state == "失败") MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary)
            }
            if (task.result == null) {
                Spacer(Modifier.height(8.dp))
                if (percent == null || task.state == "等待") LinearProgressIndicator(Modifier.fillMaxWidth())
                else LinearProgressIndicator({ percent / 100f }, Modifier.fillMaxWidth())
            }
            if (task.error.isNotBlank()) Text(task.error, color = MaterialTheme.colorScheme.error)
            Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.heightIn(min = 36.dp)) {
                val bytes = if (task.result != null) formatFileSize(task.size) else
                    formatFileSize(task.sent) + (percent?.let { " / ${formatFileSize(task.size)} · $it%" } ?: "")
                Text(bytes + (if (task.routeCount > 0) " · ${task.routeCount} 路" else ""),
                    Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (!staging) {
                    val link = task.result
                    if (link != null) {
                        IconButton(enabled = phase == "已完成", onClick = {
                            QuickShareController.copy(link.url(task.base))
                            android.widget.Toast.makeText(context, "链接已复制", android.widget.Toast.LENGTH_SHORT).show()
                        }) { Icon(Icons.Default.ContentCopy, "复制链接") }
                    } else if (task.running) {
                        IconButton(onClick = { QuickShareController.pause(task.id) }) { Icon(Icons.Default.Pause, "暂停") }
                    } else {
                        IconButton(onClick = { QuickShareService.start(context); QuickShareController.start(task.id) }) {
                            Icon(Icons.Default.PlayArrow, "继续上传")
                        }
                    }
                    IconButton(onClick = { scope.launch { QuickShareController.remove(task.id) } }) {
                        Icon(Icons.Default.Close, if (link == null) "取消任务" else "移除记录")
                    }
                }
            }
        }
    }
}
