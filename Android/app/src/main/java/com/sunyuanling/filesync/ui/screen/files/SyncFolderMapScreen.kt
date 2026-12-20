// ui/screen/files/SyncFolderMapScreen.kt
// 职责：同步文件夹映射页。
// 系统始终只保留一个同步文件夹，由 Windows 端创建（服务器权威）；本页只做**本设备**的事：
// 给这个 folder 指定本地目录映射 + 本机启用开关。映射存本地（SyncMappingStore），
// 不上传服务器——各设备各自维护自己的映射。
package com.sunyuanling.filesync.ui.screen.files

import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavController
import com.sunyuanling.filesync.api.sync.SyncFolderInfo
import com.sunyuanling.filesync.sync.SyncMapping
import com.sunyuanling.filesync.ui.components.files.ErrorCard
import com.sunyuanling.filesync.ui.viewModel.sync.SyncFolderMapViewModel

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncFolderMapScreen(navController: NavController) {
    val vm = viewModel<SyncFolderMapViewModel>()
    val state by vm.uiState.collectAsState()
    val mappings by vm.mappings.collectAsState()
    var editingId by remember { mutableStateOf<Long?>(null) }
    var removingId by remember { mutableStateOf<Long?>(null) }

    // 未映射提示：这个 folder 只弹一次，用户选"稍后"后不再重复打扰
    var prompted by remember { mutableStateOf(false) }
    var showUnmappedPrompt by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) { vm.refresh() }

    LaunchedEffect(state.folder, mappings) {
        val f = state.folder
        showUnmappedPrompt = f != null && !prompted &&
            mappings[f.id]?.takeIf { it.localPath.isNotEmpty() } == null
    }

    val currentFolder = state.folder
    if (showUnmappedPrompt && currentFolder != null) {
        AlertDialog(
            onDismissRequest = {
                prompted = true
                showUnmappedPrompt = false
            },
            title = { Text("同步文件夹尚未映射") },
            text = {
                Text(
                    "该同步文件夹在本设备未设置本地目录，是否使用默认路径" +
                        "「${vm.defaultPathFor(currentFolder)}」自动映射并启用？"
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    vm.mapDefault(currentFolder)
                    prompted = true
                    showUnmappedPrompt = false
                }) { Text("使用默认路径映射") }
            },
            dismissButton = {
                TextButton(onClick = {
                    prompted = true
                    showUnmappedPrompt = false
                }) { Text("稍后手动设置") }
            }
        )
    }

    // 固定正在编辑的编号，避免刷新完成后把路径写给另一目录。
    editingId?.let { id ->
        val folder = currentFolder?.takeIf { it.id == id }
        val existing = mappings[id]
        var path by remember(id) {
            mutableStateOf(existing?.localPath ?: folder?.let(vm::defaultPathFor).orEmpty())
        }
        var failed by remember(id) { mutableStateOf(false) }
        val parts = path.trim().split('/')
        val valid = path.trim().startsWith("/") && ".." !in parts &&
            parts.any { it.isNotBlank() && it != "." }
        AlertDialog(
            onDismissRequest = { editingId = null },
            title = { Text("本地目录映射") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(folder?.name?.ifEmpty { folder.remotePath } ?: "本机映射 #$id", fontWeight = FontWeight.Medium)
                    OutlinedTextField(
                        value = path,
                        onValueChange = { path = it },
                        label = { Text("本地目录绝对路径") },
                        modifier = Modifier.fillMaxWidth()
                    )
                    if (!valid) Text("请选择根目录下的具体文件夹，路径不能包含 ..")
                    if (failed) Text("保存失败，请检查目录和后台服务")
                    if (folder != null) TextButton(onClick = { path = vm.defaultPathFor(folder) }) {
                        Text("使用默认路径", fontSize = 13.sp)
                    }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = valid && (existing != null || folder != null),
                    onClick = {
                        failed = !vm.setMapping(id, path.trim(), existing?.enabled ?: true)
                        if (!failed) editingId = null
                    }
                ) { Text("保存") }
            },
            dismissButton = {
                TextButton(onClick = { editingId = null }) { Text("取消") }
            }
        )
    }

    removingId?.let { id ->
        AlertDialog(
            onDismissRequest = { removingId = null },
            title = { Text("解除本机映射？") },
            text = { Text("将停止同步目录 #$id，已有文件会保留。重新绑定需要连接服务器。") },
            confirmButton = {
                TextButton(onClick = {
                    prompted = true
                    vm.removeMapping(id)
                    removingId = null
                }) { Text("解除映射") }
            },
            dismissButton = { TextButton(onClick = { removingId = null }) { Text("取消") } }
        )
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("同步文件夹") },
                navigationIcon = {
                    IconButton(onClick = { navController.navigateUp() }) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "返回")
                    }
                },
                actions = {
                    IconButton(onClick = { vm.refresh() }, enabled = !state.loading) {
                        Icon(Icons.Default.Refresh, contentDescription = "刷新")
                    }
                }
            )
        }
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Text(
                text = "系统始终只保留一个同步文件夹，由桌面端创建；这里只设置本设备的本地目录映射与启用状态。",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.outline,
                modifier = Modifier.padding(vertical = 8.dp)
            )
            if (state.loading) {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(16.dp),
                    horizontalArrangement = Arrangement.Center
                ) { CircularProgressIndicator() }
            }
            state.error?.let { ErrorCard(message = it) }
            if (currentFolder == null && mappings.isNotEmpty()) {
                Text("显示本机已保存的映射。可离线修改，远端状态待连接后确认。")
                mappings.values.forEach { local ->
                    FolderMapCard(
                        folder = null,
                        mapping = local,
                        onEdit = { editingId = local.folderId },
                        onRemove = { removingId = local.folderId },
                        onToggle = { enabled -> vm.setMapping(local.folderId, local.localPath, enabled) }
                    )
                }
            }
            if (!state.loading && currentFolder == null && state.error == null && mappings.isEmpty()) {
                Text(
                    text = "暂无同步文件夹，请先在桌面端创建",
                    fontSize = 14.sp,
                    color = MaterialTheme.colorScheme.outline,
                    modifier = Modifier.padding(vertical = 24.dp)
                )
            }
            currentFolder?.let { folder ->
                FolderMapCard(
                    folder = folder,
                    mapping = mappings[folder.id],
                    onEdit = { editingId = folder.id },
                    onRemove = { removingId = folder.id },
                    onToggle = { enabled ->
                        val m = mappings[folder.id]
                        if (m != null) {
                            vm.setMapping(folder.id, m.localPath, enabled)
                        } else if (enabled) {
                            // 未映射时打开即先设默认路径
                            vm.setMapping(folder.id, vm.defaultPathFor(folder), true)
                        }
                    }
                )
            }
        }
    }
}

@Composable
private fun FolderMapCard(
    folder: SyncFolderInfo?,
    mapping: SyncMapping?,
    onEdit: () -> Unit,
    onRemove: () -> Unit,
    onToggle: (Boolean) -> Unit,
) {
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = if (folder == null) "本机映射 #${mapping?.folderId}" else folder.name.ifEmpty { folder.remotePath.substringAfterLast('/').substringAfterLast('\\') },
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        text = if (folder == null) "远端状态未知" else "远端 ${folder.remotePath} · ${directionLabel(folder.direction)}" +
                                if (!folder.enabled) " · 服务端已停用" else "",
                        fontSize = 12.sp,
                        color = MaterialTheme.colorScheme.outline,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Switch(
                    checked = mapping?.enabled == true,
                    onCheckedChange = onToggle,
                    enabled = folder?.enabled ?: true
                )
            }
            HorizontalDivider()
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = mapping?.localPath ?: "未映射本地目录",
                    fontSize = 12.sp,
                    color = if (mapping == null) MaterialTheme.colorScheme.error
                    else MaterialTheme.colorScheme.outline,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                if (mapping != null) TextButton(onClick = onRemove) { Text("解除", fontSize = 13.sp) }
                TextButton(onClick = onEdit) { Text("设置", fontSize = 13.sp) }
            }
        }
    }
}

private fun directionLabel(direction: String): String = when (direction) {
    "two_way" -> "双向"
    "upload_only" -> "仅上传"
    "download_only" -> "仅下载"
    else -> direction
}
