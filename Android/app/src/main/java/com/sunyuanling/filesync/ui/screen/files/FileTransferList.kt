package com.sunyuanling.filesync.ui.screen.files

import android.os.Build
import androidx.activity.compose.BackHandler
import androidx.annotation.RequiresApi
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.Sort
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.*
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.launch
import androidx.navigation.NavController
import com.sunyuanling.filesync.router.PreviewDestination
import com.sunyuanling.filesync.ui.viewModel.transmission.FileTransferStatus
import com.sunyuanling.filesync.ui.viewModel.files.FileTransferListViewModel
import com.sunyuanling.filesync.ui.viewModel.files.SortBy
import com.sunyuanling.filesync.ui.viewModel.files.UploadRow
import com.sunyuanling.filesync.ui.viewModel.files.UploadAction
import com.sunyuanling.filesync.util.formatFileSize
import androidx.compose.ui.text.style.TextOverflow


@RequiresApi(Build.VERSION_CODES.O)
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FileTransferListScreen(
    onBackClick: () -> Unit,
    modifier: Modifier = Modifier,
    navController: NavController,
    viewModel: FileTransferListViewModel = viewModel()
) {
    val uploads by viewModel.uploads.collectAsState(initial = emptyList())
    val transferItems by viewModel.transferItems.collectAsState()
    val filterStatus by viewModel.filterStatus.collectAsState()
    val sortBy by viewModel.sortBy.collectAsState()
    val isLoading by viewModel.isLoading.collectAsState()
    val errorMessage by viewModel.errorMessage.collectAsState()
    val successMessage by viewModel.successMessage.collectAsState()
    val total by viewModel.total.collectAsState()
    val isMultiSelect by viewModel.isMultiSelect.collectAsState()
    val selectedItems by viewModel.selectedItems.collectAsState()

    var showFilterMenu by remember { mutableStateOf(false) }
    var showSortMenu by remember { mutableStateOf(false) }

    val quick = visibleQuickTasks()
    val uploadRows = remember(uploads, filterStatus, sortBy) {
        val rows = uploads.filter { filterStatus == null || it.status == filterStatus }
        when (sortBy) {
            SortBy.TIME_DESC -> rows
            SortBy.TIME_ASC -> rows.asReversed()
            SortBy.NAME_ASC -> rows.sortedBy { it.name }
            SortBy.NAME_DESC -> rows.sortedByDescending { it.name }
            SortBy.SIZE_ASC -> rows.sortedBy { it.total }
            SortBy.SIZE_DESC -> rows.sortedByDescending { it.total }
        }.sortedBy { it.status.isTerminated }
    }
    val quickRows = quick.filter { task ->
        filterStatus == null || when (task.state) {
            "等待" -> FileTransferStatus.WAITING
            "正在暂存", "上传中" -> if (task.percent == 100) FileTransferStatus.VERIFYING else FileTransferStatus.TRANSFERRING
            "已暂停" -> FileTransferStatus.PAUSED
            "失败" -> FileTransferStatus.FAILED
            "已完成" -> FileTransferStatus.COMPLETED
            else -> FileTransferStatus.CANCELLED
        } == filterStatus
    }
    val filteredItems = remember(transferItems, filterStatus, sortBy) {
        viewModel.getFilteredAndSortedItems()
    }

    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    LaunchedEffect(quick.firstOrNull()?.id) {
        if (quick.firstOrNull()?.running == true) listState.scrollToItem(0)
    }

    // 记录无限下滑，往下翻过一屏后给出「回到顶部」
    val showBackToTop by remember { derivedStateOf { listState.firstVisibleItemIndex > 4 } }

    val reachedBottom by remember {
        derivedStateOf {
            val lastVisibleItem = listState.layoutInfo.visibleItemsInfo.lastOrNull()
            lastVisibleItem != null && lastVisibleItem.index >= listState.layoutInfo.totalItemsCount - 3
        }
    }
    LaunchedEffect(reachedBottom) {
        if (reachedBottom && !isLoading) viewModel.loadMore()
    }

    val snackbarHostState = remember { SnackbarHostState() }
    LaunchedEffect(errorMessage) {
        errorMessage?.let { snackbarHostState.showSnackbar(it); viewModel.dismissError() }
    }
    LaunchedEffect(successMessage) {
        successMessage?.let { snackbarHostState.showSnackbar(it); viewModel.dismissSuccess() }
    }

    // 物理返回键：多选模式下退出多选而不是返回页面
    BackHandler(enabled = isMultiSelect) {
        viewModel.exitMultiSelect()
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        floatingActionButton = {
            AnimatedVisibility(visible = showBackToTop, enter = fadeIn(), exit = fadeOut()) {
                SmallFloatingActionButton(
                    onClick = { scope.launch { listState.animateScrollToItem(0) } },
                    containerColor = MaterialTheme.colorScheme.primaryContainer,
                    contentColor = MaterialTheme.colorScheme.onPrimaryContainer
                ) {
                    Icon(Icons.Default.KeyboardArrowUp, "回到顶部")
                }
            }
        },
        topBar = {
            if (isMultiSelect) {
                // 多选模式 TopBar
                TopAppBar(
                    title = { Text("已选 ${selectedItems.size} 项") },
                    navigationIcon = {
                        IconButton(onClick = { viewModel.exitMultiSelect() }) {
                            Icon(Icons.Default.Close, "退出多选")
                        }
                    },
                    actions = {
                        TextButton(onClick = { viewModel.selectAll() }) {
                            Text("全选")
                        }
                        IconButton(
                            onClick = { viewModel.deleteSelected() },
                            enabled = selectedItems.isNotEmpty()
                        ) {
                            Icon(Icons.Default.Delete, "删除选中")
                        }
                    },
                    colors = TopAppBarDefaults.topAppBarColors(
                        containerColor = MaterialTheme.colorScheme.primaryContainer
                    )
                )
            } else {
                // 普通模式 TopBar（原来的不变）
                TopAppBar(
                    title = {
                        Column {
                            Text("传输列表")
                            if (total > 0) {
                                Text(
                                    "下载记录 · $total 条",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                    },
                    navigationIcon = {
                        IconButton(onClick = onBackClick) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, "返回")
                        }
                    },
                    actions = {
                        // 筛选、排序、更多按钮（原来的不变）
                        Box {
                            IconButton(onClick = { showFilterMenu = true }) {
                                Icon(Icons.Default.FilterList, "筛选")
                            }
                            DropdownMenu(expanded = showFilterMenu, onDismissRequest = { showFilterMenu = false }) {
                                DropdownMenuItem(
                                    text = { Text("全部") },
                                    onClick = { viewModel.setFilter(null); showFilterMenu = false },
                                    leadingIcon = { if (filterStatus == null) Icon(Icons.Default.Check, null) }
                                )
                                FileTransferStatus.entries.forEach { status ->
                                    DropdownMenuItem(
                                        text = { Text(status.displayName) },
                                        onClick = { viewModel.setFilter(status); showFilterMenu = false },
                                        leadingIcon = { if (filterStatus == status) Icon(Icons.Default.Check, null) }
                                    )
                                }
                            }
                        }
                        Box {
                            IconButton(onClick = { showSortMenu = true }) {
                                Icon(Icons.AutoMirrored.Filled.Sort, "排序")
                            }
                            DropdownMenu(expanded = showSortMenu, onDismissRequest = { showSortMenu = false }) {
                                SortBy.entries.forEach { sort ->
                                    DropdownMenuItem(
                                        text = { Text(sort.displayName) },
                                        onClick = { viewModel.setSortBy(sort); showSortMenu = false },
                                        leadingIcon = { if (sortBy == sort) Icon(Icons.Default.Check, null) }
                                    )
                                }
                            }
                        }
                        Box {
                            var showClearMenu by remember { mutableStateOf(false) }
                            IconButton(onClick = { showClearMenu = true }) {
                                Icon(Icons.Default.MoreVert, "更多")
                            }
                            DropdownMenu(expanded = showClearMenu, onDismissRequest = { showClearMenu = false }) {
                                DropdownMenuItem(
                                    text = { Text("清空已完成下载") },
                                    onClick = { viewModel.clearCompleted(); showClearMenu = false }
                                )
                                DropdownMenuItem(
                                    text = { Text("清空全部下载") },
                                    onClick = { viewModel.clearAll(); showClearMenu = false }
                                )
                            }
                        }
                    }
                )
            }
        }
    ) { padding ->
        PullToRefreshBox(
            isRefreshing = isLoading && transferItems.isEmpty(),
            onRefresh = { viewModel.loadTransferHistory() },
            modifier = modifier.fillMaxSize().padding(padding)
        ) {
            Column(Modifier.fillMaxSize()) {
                if (!isMultiSelect) {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("上传 ${uploads.size} · 快传 ${quick.size}", Modifier.weight(1f),
                            style = MaterialTheme.typography.titleMedium)
                        TextButton({ navController.navigate(com.sunyuanling.filesync.router.FileUploadDestination) }) {
                            Text("新建上传")
                        }
                    }
                }
                if (filteredItems.isEmpty() && !isLoading && quickRows.isEmpty() && uploadRows.isEmpty()) {
                    Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Column(
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(8.dp)
                        ) {
                            Icon(Icons.Default.CloudQueue, null, Modifier.size(64.dp), tint = MaterialTheme.colorScheme.outline)
                            Text("暂无传输记录", color = MaterialTheme.colorScheme.outline)
                            TextButton(onClick = { viewModel.loadTransferHistory() }) { Text("点击刷新") }
                        }
                    }
                } else {
                    LazyColumn(
                        state = listState,
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        if (!isMultiSelect && uploadRows.isNotEmpty()) {
                            item("upload-header") { Text("上传", style = MaterialTheme.typography.titleMedium) }
                            items(uploadRows, key = { "upload-" + it.id }) { row ->
                                UploadTaskRow(row) { action -> viewModel.controlUpload(row.id, action) }
                            }
                        }
                        if (!isMultiSelect && quickRows.isNotEmpty()) {
                            item("quick-header") {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text("快传", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                                    TextButton(onClick = { navController.navigate(com.sunyuanling.filesync.router.QuickShareDestination) }) {
                                        Text("全部快传 · ${quick.size}  ›")
                                    }
                                }
                            }
                            items(quickRows, key = { "quick-" + it.id }) { QuickTaskRow(it) }
                        }
                        if (!isMultiSelect && filteredItems.isNotEmpty() && (uploadRows.isNotEmpty() || quickRows.isNotEmpty())) {
                            item("download-header") { Text("下载", style = MaterialTheme.typography.titleMedium) }
                        }
                        items(filteredItems, key = { it.id }) { item ->
                            val isSelected = selectedItems.any { it.id == item.id }
                            TransferItemCard(
                                item = item,
                                isMultiSelect = isMultiSelect,
                                isSelected = isSelected,
                                onLongClick = { viewModel.enterMultiSelect(item) },
                                onClick = {
                                    if (isMultiSelect) {
                                        viewModel.toggleSelectItem(item)
                                    } else if (item.isDir) {
                                        // 目录不能预览
                                    } else if (item.sourcePath.isNotEmpty()) {
                                        // 单击 → 在线预览（与文件页一致；不支持的类型在预览页给下载入口）
                                        navController.navigate(
                                            PreviewDestination(
                                                path = item.sourcePath,
                                                name = item.name,
                                                size = item.size,
                                                extension = item.name.substringAfterLast('.', "")
                                            )
                                        )
                                    } else {
                                        viewModel.showError("这条记录没有保存文件路径，无法预览")
                                    }
                                },
                                onRetry = { viewModel.retryTransfer(item.id) },
                                onCancel = { viewModel.cancelTransfer(item.id) },
                                onPause = { viewModel.pauseTransfer(item.id) },
                                onResume = { viewModel.resumeTransfer(item.id) },
                                onRemove = {
                                    val localId = item.sourceDownloadId
                                    if (localId == null) viewModel.deleteDownloadHistory(listOf(item.id))
                                    else com.sunyuanling.filesync.ui.viewModel.data.DownloadController.removeDownload(localId)
                                }
                            )
                        }
                        if (isLoading && transferItems.isNotEmpty()) {
                            item {
                                Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) {
                                    CircularProgressIndicator(modifier = Modifier.size(24.dp))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/** 操作只发给后台。等待新快照后更新进度，避免进程重建后显示虚假状态。 */
@Composable
private fun UploadTaskRow(task: UploadRow, act: (UploadAction) -> Unit) {
    OutlinedCard(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(task.name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                    style = MaterialTheme.typography.titleSmall)
                Spacer(Modifier.width(8.dp))
                TransferStatusChip(task.status, upload = true)
            }
            Text("上传至 ${task.destination.ifBlank { "/" }}", maxLines = 1, overflow = TextOverflow.MiddleEllipsis,
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (task.status.isActive || task.status == FileTransferStatus.PAUSED) {
                LinearProgressIndicator({ task.progress }, Modifier.fillMaxWidth())
            }
            if (task.error.isNotBlank()) Text(task.error, color = MaterialTheme.colorScheme.error)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("${formatFileSize(task.done)} / ${formatFileSize(task.total)}", Modifier.weight(1f),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                when {
                    task.status.isActive -> IconButton({ act(UploadAction.PAUSE) }) { Icon(Icons.Default.Pause, "暂停上传") }
                    task.status == FileTransferStatus.PAUSED -> IconButton({ act(UploadAction.RESUME) }) { Icon(Icons.Default.PlayArrow, "继续上传") }
                    task.status == FileTransferStatus.FAILED -> IconButton({ act(UploadAction.RETRY) }) { Icon(Icons.Default.Refresh, "重试上传") }
                }
                if (task.status.isTerminated) {
                    IconButton({ act(UploadAction.REMOVE) }) { Icon(Icons.Default.Close, "移除上传记录") }
                } else {
                    IconButton({ act(UploadAction.CANCEL) }) { Icon(Icons.Default.Cancel, "取消上传") }
                }
            }
        }
    }
}

@Composable
fun TransferStatusChip(status: FileTransferStatus, upload: Boolean = false) {
    val (backgroundColor, contentColor, icon) = when (status) {
        FileTransferStatus.UNCONFIRMED -> Triple(
            MaterialTheme.colorScheme.surfaceVariant,
            MaterialTheme.colorScheme.onSurfaceVariant,
            Icons.Default.History
        )
        FileTransferStatus.VERIFYING -> Triple(
            MaterialTheme.colorScheme.primaryContainer,
            MaterialTheme.colorScheme.onPrimaryContainer,
            Icons.Default.Verified
        )
        FileTransferStatus.WAITING -> Triple(
            MaterialTheme.colorScheme.secondaryContainer,
            MaterialTheme.colorScheme.onSecondaryContainer,
            Icons.Default.Schedule
        )
        FileTransferStatus.TRANSFERRING -> Triple(
            MaterialTheme.colorScheme.primaryContainer,
            MaterialTheme.colorScheme.onPrimaryContainer,
            if (upload) Icons.Default.CloudUpload else Icons.Default.CloudDownload
        )
        FileTransferStatus.PAUSED -> Triple(
            MaterialTheme.colorScheme.surfaceVariant,
            MaterialTheme.colorScheme.onSurfaceVariant,
            Icons.Default.Pause
        )
        FileTransferStatus.COMPLETED -> Triple(
            MaterialTheme.colorScheme.primaryContainer,
            MaterialTheme.colorScheme.onPrimaryContainer,
            Icons.Default.CheckCircle
        )
        FileTransferStatus.FAILED -> Triple(
            MaterialTheme.colorScheme.errorContainer,
            MaterialTheme.colorScheme.onErrorContainer,
            Icons.Default.Error
        )
        FileTransferStatus.CANCELLED -> Triple(
            MaterialTheme.colorScheme.surfaceVariant,
            MaterialTheme.colorScheme.onSurfaceVariant,
            Icons.Default.Cancel
        )
    }

    Surface(
        shape = RoundedCornerShape(12.dp),
        color = backgroundColor
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Icon(
                icon,
                contentDescription = null,
                modifier = Modifier.size(16.dp),
                tint = contentColor
            )
            Text(
                status.displayName,
                style = MaterialTheme.typography.labelSmall,
                color = contentColor
            )
        }
    }
}




