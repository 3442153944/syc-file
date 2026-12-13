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


@RequiresApi(Build.VERSION_CODES.O)
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FileTransferListScreen(
    onBackClick: () -> Unit,
    modifier: Modifier = Modifier,
    navController: NavController,
    viewModel: FileTransferListViewModel = viewModel()
) {
    val uploads = com.sunyuanling.filesync.ui.viewModel.files.sharedUpload(navController)
    val progress by uploads.currentUploadProgress.collectAsState()
    val result by uploads.lastResult.collectAsState()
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
    val recentQuick = quick.take(maxOf(1, quick.count { it.running }))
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
                                    text = { Text("清空已完成") },
                                    onClick = { viewModel.clearCompleted(); showClearMenu = false }
                                )
                                DropdownMenuItem(
                                    text = { Text("清空全部") },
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
                        Column(Modifier.weight(1f)) {
                            val task = progress
                            Text(task?.let { "正在上传 · ${it.currentIndex}/${it.totalCount}" } ?: result ?: "上传文件",
                                style = MaterialTheme.typography.titleMedium)
                            if (task != null) {
                                Text(task.fileName, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.MiddleEllipsis)
                                LinearProgressIndicator({ task.progress }, Modifier.fillMaxWidth())
                            }
                        }
                        TextButton({ navController.navigate(com.sunyuanling.filesync.router.FileUploadDestination) }) {
                            Text(if (progress == null) "新建上传" else "管理上传")
                        }
                    }
                }
                if (filteredItems.isEmpty() && !isLoading && quick.isEmpty()) {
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
                        if (!isMultiSelect && quick.isNotEmpty()) {
                            item("quick-header") {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text("快传", Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                                    TextButton(onClick = { navController.navigate(com.sunyuanling.filesync.router.QuickShareDestination) }) {
                                        Text("全部快传 · ${quick.size}  ›")
                                    }
                                }
                            }
                            items(recentQuick, key = { "quick-" + it.id }) { QuickTaskRow(it) }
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

@Composable
fun TransferStatusChip(status: FileTransferStatus) {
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
            Icons.Default.CloudDownload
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




