// ui/screen/files/FileUploadScreen.kt
package com.sunyuanling.filesync.ui.screen.files

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.navigation.NavController
import com.sunyuanling.filesync.ui.viewModel.files.FileUploadViewModel
import com.sunyuanling.filesync.ui.viewModel.files.UploadState
import com.sunyuanling.filesync.util.formatFileSize

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FileUploadScreen(
    onBackClick: () -> Unit,
    modifier: Modifier = Modifier,
    navController: NavController,
    viewModel: FileUploadViewModel = com.sunyuanling.filesync.ui.viewModel.files.sharedUpload(navController),
) {
    val uploadState by viewModel.uploadState.collectAsState()
    val selectedFiles by viewModel.selectedFiles.collectAsState()
    val currentProgress by viewModel.currentUploadProgress.collectAsState()
    val importing by viewModel.importing.collectAsState()
    val space by viewModel.space.collectAsState()
    val spaceError by viewModel.spaceError.collectAsState()

    val uploading = uploadState is UploadState.Uploading
    val busy = importing || uploading
    val ready = spaceError == null && space != null
    val total = remember(selectedFiles) { selectedFiles.sumOf { it.size } }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.GetMultipleContents()) {
        uris: List<Uri> -> viewModel.importFiles(uris)
    }
    LaunchedEffect(viewModel) {
        if (!uploading) viewModel.refreshUploadSpace()
    }

    Scaffold(
        modifier = modifier,
        contentWindowInsets = WindowInsets(0),
        topBar = {
            TopAppBar(
                windowInsets = WindowInsets(0),
                title = { Text("上传文件", style = MaterialTheme.typography.titleMedium) },
                navigationIcon = {
                    IconButton(onClick = onBackClick) { Icon(Icons.Default.ArrowBack, "返回") }
                },
                actions = {
                    if (!busy && selectedFiles.isNotEmpty()) {
                        TextButton(onClick = viewModel::clearFiles) { Text("清空") }
                    }
                }
            )
        }
    ) { padding ->
        Column(
            Modifier.fillMaxSize().padding(padding).padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                item {
                    OutlinedCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Icon(Icons.Default.Cloud, null, tint = MaterialTheme.colorScheme.primary)
                                Spacer(Modifier.width(8.dp))
                                Text("我的空间", Modifier.weight(1f), fontWeight = FontWeight.Medium)
                                space?.let {
                                    val quota = if (it.quotaBytes > 0) " / " + formatFileSize(it.quotaBytes) else " 已用"
                                    Text(formatFileSize(it.usedBytes) + quota, style = MaterialTheme.typography.bodySmall)
                                }
                            }
                            val current = space
                            if (spaceError != null) {
                                Text(spaceError.orEmpty(), color = MaterialTheme.colorScheme.error)
                                TextButton(onClick = viewModel::refreshUploadSpace, enabled = !busy) { Text("重新加载") }
                            } else if (current == null) {
                                LinearProgressIndicator(Modifier.fillMaxWidth())
                            } else if (current.quotaBytes > 0) {
                                LinearProgressIndicator(
                                    progress = { (current.usedBytes.toFloat() / current.quotaBytes).coerceIn(0f, 1f) },
                                    modifier = Modifier.fillMaxWidth()
                                )
                            }
                        }
                    }
                }
                if (!busy && ready && selectedFiles.isEmpty()) {
                    item {
                        Card(
                            onClick = { picker.launch("*/*") },
                            modifier = Modifier.fillMaxWidth(),
                            colors = CardDefaults.cardColors(
                                containerColor = MaterialTheme.colorScheme.primaryContainer,
                                contentColor = MaterialTheme.colorScheme.onPrimaryContainer
                            )
                        ) {
                            Column(
                                Modifier.fillMaxWidth().padding(20.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(8.dp)
                            ) {
                                Icon(Icons.Default.UploadFile, null, Modifier.size(32.dp))
                                Text("选择文件", style = MaterialTheme.typography.titleMedium)
                                Text("支持多选，上传后自动保存到我的空间", style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
                if (importing) item {
                    Text("正在准备文件…")
                    LinearProgressIndicator(Modifier.fillMaxWidth())
                }
                if (!uploading && selectedFiles.isNotEmpty()) {
                    item {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("已选 ${selectedFiles.size} 个 · ${formatFileSize(total)}", Modifier.weight(1f))
                            TextButton(enabled = !busy, onClick = { picker.launch("*/*") }) {
                                Icon(Icons.Default.Add, null)
                                Text("继续添加")
                            }
                        }
                    }
                }
                if (uploading) item {
                    val progress = currentProgress
                    if (progress == null) {
                        Text("正在确认上传空间…")
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                    } else {
                        Text("正在上传 ${progress.currentIndex}/${progress.totalCount} · ${(progress.progress * 100).toInt()}%")
                        LinearProgressIndicator(progress = { progress.progress }, modifier = Modifier.fillMaxWidth())
                    }
                }
                item {
                    when (val state = uploadState) {
                        is UploadState.Success -> Text("已上传 ${state.count} 个文件", color = MaterialTheme.colorScheme.primary)
                        is UploadState.PartialSuccess -> Text("成功 ${state.successCount} 个，失败 ${state.failCount} 个，可重试剩余文件", color = MaterialTheme.colorScheme.error)
                        is UploadState.Error -> Text(state.message, color = MaterialTheme.colorScheme.error)
                        else -> Unit
                    }
                }
                items(selectedFiles, key = { it.path }) { file ->
                    ListItem(
                        headlineContent = { Text(file.name, maxLines = 2, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis) },
                        supportingContent = { Text(formatFileSize(file.size)) },
                        leadingContent = { Icon(Icons.Default.InsertDriveFile, null, tint = MaterialTheme.colorScheme.primary) },
                        trailingContent = {
                            if (!busy) IconButton(onClick = { viewModel.removeFile(file) }) {
                                Icon(Icons.Default.Close, "移除")
                            }
                        }
                    )
                }
            }
            if (uploading) {
                OutlinedButton(onClick = viewModel::cancelUpload, modifier = Modifier.fillMaxWidth()) {
                    Text("取消上传")
                }
            } else if (selectedFiles.isNotEmpty()) {
                Button(
                    onClick = viewModel::uploadFiles, enabled = ready && !busy,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
                ) {
                    Icon(Icons.Default.CloudUpload, null)
                    Spacer(Modifier.width(8.dp))
                    Text("开始上传 · ${formatFileSize(total)}")
                }
            }
        }
    }
}
