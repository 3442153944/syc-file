// ui/viewModel/files/FileTransferListViewModel.kt
package com.sunyuanling.filesync.ui.viewModel.files

import com.sunyuanling.filesync.util.TransferPathStore
import com.sunyuanling.filesync.util.parseServerTime
import android.util.Log
import com.sunyuanling.filesync.core.TransferBackend
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.withContext
import org.json.JSONObject
import android.widget.Toast
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.example.filesync.data.sync.WebSocketManager
import com.example.filesync.data.sync.WsMessage
import com.sunyuanling.filesync.api.file.DeleteDownloadHistoryParams
import com.sunyuanling.filesync.api.file.DownloadHistoryParams
import com.sunyuanling.filesync.api.file.FileApi
import com.sunyuanling.filesync.api.file.DownloadHistoryItem
import com.sunyuanling.filesync.dataClass.DownloadStatus
import com.sunyuanling.filesync.ui.viewModel.data.DownloadController
import com.sunyuanling.filesync.ui.viewModel.transmission.FileTransferStatus
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.ensureActive
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive

/** 保留后台字符串 ID，避免与下载历史的整数 ID 冲突。快传由共享快传队列显示。 */
internal data class UploadRow(
    val id: String, val name: String, val destination: String, val status: FileTransferStatus,
    val done: Long, val total: Long, val error: String
) {
    val progress: Float get() = if (total <= 0L) 0f else (done.toFloat() / total).coerceIn(0f, 1f)

    companion object {
        fun from(task: JSONObject): UploadRow? {
            if (task.optString("kind") != "upload") return null
            val id = task.optString("id").takeIf { it.isNotEmpty() } ?: return null
            val done = task.optLong("done")
            val total = task.optLong("total")
            val phase = when (task.optString("state")) {
                "queued" -> FileTransferStatus.WAITING
                "running" -> if (total > 0 && done == total) FileTransferStatus.VERIFYING else FileTransferStatus.TRANSFERRING
                "paused" -> FileTransferStatus.PAUSED
                "failed" -> FileTransferStatus.FAILED
                "completed" -> FileTransferStatus.COMPLETED
                "cancelled" -> FileTransferStatus.CANCELLED
                else -> return null
            }
            return UploadRow(id, task.optString("name"), task.optString("remote"), phase,
                done, total, task.optString("error"))
        }
    }
}

internal enum class UploadAction(val op: String) {
    PAUSE("transfer_pause"), RESUME("transfer_resume"), RETRY("transfer_retry"),
    CANCEL("transfer_cancel"), REMOVE("transfer_remove")
}

class FileTransferListViewModel : ViewModel() {
    /** 快照已按创建时间降序排列，重新进入界面仍以后台为准。 */
    internal val uploads = TransferBackend.tasks.map { rows ->
        rows.mapNotNull { UploadRow.from(it) }.distinctBy { it.id }
    }.distinctUntilChanged()

    internal fun controlUpload(id: String, action: UploadAction) {
        viewModelScope.launch {
            try {
                withContext(Dispatchers.IO) {
                    TransferBackend.call(action.op, JSONObject().put("id", id))
                }
            } catch (e: Exception) {
                ensureActive()
                showError(e.message ?: "上传操作失败")
            }
        }
    }


    private val _transferItems = MutableStateFlow<List<FileTransferItem>>(emptyList())
    val transferItems: StateFlow<List<FileTransferItem>> = _transferItems

    private val _filterStatus = MutableStateFlow<FileTransferStatus?>(null)
    val filterStatus: StateFlow<FileTransferStatus?> = _filterStatus

    private val _sortBy = MutableStateFlow(SortBy.TIME_DESC)
    val sortBy: StateFlow<SortBy> = _sortBy

    private val _isLoading = MutableStateFlow(false)
    val isLoading: StateFlow<Boolean> = _isLoading

    private val _errorMessage = MutableStateFlow<String?>(null)
    val errorMessage: StateFlow<String?> = _errorMessage

    private val _successMessage = MutableStateFlow<String?>(null)
    val successMessage: StateFlow<String?> = _successMessage

    private val _total = MutableStateFlow(0L)
    val total: StateFlow<Long> = _total

    private var currentPage = 1
    private val pageSize = 20
    private var hasMore = true

    private val json = Json { ignoreUnknownKeys = true }

    //选择的下载项
    private val _selectedItems = MutableStateFlow<List<FileTransferItem>>(emptyList())
    val selectedItems: StateFlow<List<FileTransferItem>> = _selectedItems

    //进入多选模式
    private val _isMultiSelect = MutableStateFlow(false)
    val isMultiSelect: StateFlow<Boolean> = _isMultiSelect


    init {
        loadTransferHistory()
        observeWebSocketDownloads()
        observeActiveDownloads()
    }

    /**
     * 监听 WebSocket 下载事件，实时同步下载记录
     */
    private fun observeWebSocketDownloads() {
        viewModelScope.launch {
            WebSocketManager.messageFlow
                .filterNotNull()
                .collect { message ->
                    if (message is WsMessage.Text) {
                        try {
                            val jsonElement = json.parseToJsonElement(message.content).jsonObject
                            val type = jsonElement["type"]?.jsonPrimitive?.content
                            if (type == "file_download") {
                                val data = jsonElement["data"]?.jsonObject ?: return@collect
                                val event = data["event"]?.jsonPrimitive?.content
                                val fileName = data["file_name"]?.jsonPrimitive?.content ?: ""
                                val fileSize = data["file_size"]?.jsonPrimitive?.content?.toLongOrNull() ?: 0L
                                val historyId = data["history_id"]?.jsonPrimitive?.content?.toIntOrNull() ?: return@collect

                                when (event) {
                                    "start" -> {
                                        if (_transferItems.value.none { it.id == historyId }) {
                                            val newItem = FileTransferItem(
                                                id = historyId,
                                                name = fileName,
                                                size = fileSize,
                                                isDir = false,
                                                childrenCount = 0,
                                                progress = 0f,
                                                speed = 0L,
                                                status = FileTransferStatus.UNCONFIRMED,
                                                startTime = System.currentTimeMillis()
                                            )
                                            _transferItems.value = listOf(newItem) + _transferItems.value
                                            _total.value += 1
                                        }
                                        Log.d("FileTransferListVM", "WebSocket 下载开始: $fileName (id=$historyId)")
                                    }
                                    "completed", "failed", "cancelled" -> {
                                        if (_transferItems.value.none { it.id == historyId }) {
                                            loadTransferHistory()
                                            return@collect
                                        }
                                        val now = System.currentTimeMillis()
                                        _transferItems.value = _transferItems.value.map { item ->
                                            if (item.id == historyId) {
                                                item.copy(
                                                    status = mapDownloadStatus(event),
                                                    progress = if (event == "completed") 1f else 0f,
                                                    endTime = now
                                                )
                                            } else item
                                        }
                                        Log.d("FileTransferListVM", "WebSocket 下载完成: $fileName (id=$historyId)")
                                    }
                                }
                            }
                        } catch (e: Exception) {
                            Log.e("FileTransferListVM", "解析 WebSocket 消息失败", e)
                        }
                    }
                }
        }
    }

    private fun observeActiveDownloads() {
        viewModelScope.launch {
            var completedIds: Set<String>? = null
            DownloadController.downloads.collect { activeList ->
                // 回执成功也主动对账，不能只依赖 WS（断线重连可能错过完成事件）。
                val finished = activeList.filter { it.status == DownloadStatus.Completed }
                val newlyCompleted = completedIds?.let { old -> finished.any { it.downloadId !in old } } == true
                completedIds = finished.mapTo(mutableSetOf()) { it.downloadId }
                // 活跃下载映射（非终态），带 sourceDownloadId 以便操作转发回 Controller
                val activeItems = activeList
                    .filter { it.status != DownloadStatus.Completed }
                    .map { download ->
                        FileTransferItem(
                            id = download.downloadId.hashCode() or Int.MIN_VALUE,
                            name = download.fileName,
                            size = download.totalSize,
                            isDir = false,
                            childrenCount = 0,
                            progress = download.progress.toFloat() / 100f,
                            speed = download.speed,
                            status = when (download.status) {
                                DownloadStatus.Waiting -> FileTransferStatus.WAITING
                                DownloadStatus.Downloading -> if (download.verifying) FileTransferStatus.VERIFYING else FileTransferStatus.TRANSFERRING
                                DownloadStatus.Paused -> FileTransferStatus.PAUSED
                                DownloadStatus.Completed -> FileTransferStatus.COMPLETED
                                DownloadStatus.Failed -> FileTransferStatus.FAILED
                            },
                            sourcePath = download.filePath,
                            errorMessage = download.errorMessage,
                            startTime = download.createTime,
                            sourceDownloadId = download.downloadId,
                            historyId = download.historyId
                        )
                    }

                // 合并：活跃下载优先，历史记录补充（历史项无 sourceDownloadId）
                val activeIds = activeItems.map { it.id }.toSet()
                val historyItems = _transferItems.value.filter { it.sourceDownloadId == null && it.id !in activeIds }
                _transferItems.value = activeItems + historyItems
                if (newlyCompleted) loadTransferHistory()
            }
        }
    }


    /**
     * 加载下载历史（首次/刷新）
     */
    private var historyJob: kotlinx.coroutines.Job? = null

    fun loadTransferHistory() {
        historyJob?.cancel()
        currentPage = 1
        hasMore = true
        historyJob = viewModelScope.launch {
            _isLoading.value = true
            _errorMessage.value = null
            fetchHistory(isLoadMore = false)
            _isLoading.value = false
        }
    }

    /**
     * 加载更多
     */
    fun loadMore() {
        if (!hasMore || _isLoading.value) return
        historyJob = viewModelScope.launch {
            _isLoading.value = true
            fetchHistory(isLoadMore = true)
            _isLoading.value = false
        }
    }

    private suspend fun fetchHistory(isLoadMore: Boolean) {
        val req = DownloadHistoryParams(
            pageNum = currentPage,
            pageSize = pageSize
        )

        val result = FileApi.getDownloadHistory(req)
        kotlin.coroutines.coroutineContext.ensureActive()

        result.onSuccess { response ->
            if (response.code == 200 && response.data != null) {
                val newItems = response.data.list.take(pageSize).map { it.toTransferItem() }
                _total.value = response.data.total

                _transferItems.value = if (isLoadMore) {
                    (_transferItems.value + newItems).distinctBy { it.id }
                } else {
                    // 合并 WebSocket 实时添加的记录（避免覆盖）
                    val existingIds = newItems.map { it.id }.toSet()
                    val wsItems = _transferItems.value.filter { it.id !in existingIds }
                    newItems + wsItems
                }

                hasMore = newItems.isNotEmpty() && currentPage.toLong() * pageSize < response.data.total
                if (hasMore) currentPage++

                Log.d(TAG, "加载下载历史: ${newItems.size} 条, 总计 ${response.data.total}")
            } else {
                _errorMessage.value = response.message.ifEmpty { "加载失败" }
            }
        }.onFailure { e ->
            Log.e(TAG, "加载下载历史失败: ${e.message}")
            _errorMessage.value = e.message ?: "网络请求失败"
        }
    }

    /**
     * 删除下载记录
     * @param ids 下载记录 ids 列表
     * */
    fun deleteDownloadHistory(ids: List<Int>) {
        viewModelScope.launch {
            FileApi.deleteDownloadHistory(DeleteDownloadHistoryParams(ids)).onSuccess { response ->
                if (response.code == 200 && response.data != null) {
                    Log.d(TAG, "删除下载记录成功")
                    for(id in ids){
                        removeTransferItem(id)
                    }
                    loadTransferHistory()

                    //提示
                    _successMessage.value = "删除成功"
                } else {
                    _errorMessage.value = response.message.ifEmpty { "删除失败" }
                }
            }.onFailure { e ->
                Log.e(TAG, "删除下载记录失败: ${e.message}")
                _errorMessage.value = e.message ?: "网络请求失败"
            }
        }
    }

    // ==================== 本地传输管理 ====================

    fun addTransferItem(item: FileTransferItem) {
        _transferItems.value = listOf(item) + _transferItems.value
    }

    fun updateTransferProgress(id: Int, progress: Float, speed: Long) {
        _transferItems.value = _transferItems.value.map { item ->
            if (item.id == id) item.copy(progress = progress, speed = speed) else item
        }
    }

    fun updateTransferStatus(id: Int, status: FileTransferStatus) {
        _transferItems.value = _transferItems.value.map { item ->
            if (item.id == id) item.copy(status = status) else item
        }
    }

    fun removeTransferItem(id: Int) {
        _transferItems.value = _transferItems.value.filter { it.id != id }
    }

    fun clearCompleted() {
        _transferItems.value = _transferItems.value.filter {
            it.status != FileTransferStatus.COMPLETED
        }
    }

    fun clearAll() {
        _transferItems.value = emptyList()
    }

    // ==================== 筛选排序 ====================

    fun setFilter(status: FileTransferStatus?) {
        _filterStatus.value = status
    }

    fun setSortBy(sortBy: SortBy) {
        _sortBy.value = sortBy
    }

    fun getFilteredAndSortedItems(): List<FileTransferItem> {
        val localIds = _transferItems.value.filter { it.sourceDownloadId != null }.mapNotNull { it.historyId }.toSet()
        var items = _transferItems.value.filterNot { it.sourceDownloadId == null && it.id in localIds }

        _filterStatus.value?.let { status ->
            items = items.filter { it.status == status }
        }

        items = when (_sortBy.value) {
            SortBy.TIME_DESC -> items.sortedByDescending { it.startTime }
            SortBy.TIME_ASC -> items.sortedBy { it.startTime }
            SortBy.NAME_ASC -> items.sortedBy { it.name }
            SortBy.NAME_DESC -> items.sortedByDescending { it.name }
            SortBy.SIZE_ASC -> items.sortedBy { it.size }
            SortBy.SIZE_DESC -> items.sortedByDescending { it.size }
        }

        return items.sortedBy { it.sourceDownloadId == null }
    }

    // ==================== 传输操作 ====================

    fun retryTransfer(id: Int) {
        val item = _transferItems.value.find { it.id == id } ?: return
        val sid = item.sourceDownloadId
        if (sid != null) {
            DownloadController.retryDownload(sid)
        } else {
            updateTransferStatus(id, FileTransferStatus.WAITING)
            // 历史记录项缺 path/savePath 等信息，无法直接重试，留待后续补全
        }
    }

    fun cancelTransfer(id: Int) {
        val item = _transferItems.value.find { it.id == id } ?: return
        val sid = item.sourceDownloadId
        if (sid != null) {
            DownloadController.cancelDownload(sid)
        } else {
            updateTransferStatus(id, FileTransferStatus.CANCELLED)
        }
    }

    fun pauseTransfer(id: Int) {
        val item = _transferItems.value.find { it.id == id } ?: return
        val sid = item.sourceDownloadId ?: return
        DownloadController.pauseDownload(sid)
    }

    fun resumeTransfer(id: Int) {
        val item = _transferItems.value.find { it.id == id } ?: return
        val sid = item.sourceDownloadId
        if (sid != null) {
            DownloadController.resumeDownload(sid)
        } else {
            updateTransferStatus(id, FileTransferStatus.WAITING)
        }
    }

    fun dismissError() {
        _errorMessage.value = null
    }

    /** 供界面层提示一条错误（如点击没有路径的旧记录）。 */
    fun showError(message: String) {
        _errorMessage.value = message
    }

    fun dismissSuccess() {
        _successMessage.value = null
    }

    // 进入多选模式（长按触发）
    fun enterMultiSelect(item: FileTransferItem) {
        if (item.sourceDownloadId != null) return
        _isMultiSelect.value = true
        _selectedItems.value = listOf(item)
    }

    // 退出多选模式
    fun exitMultiSelect() {
        _isMultiSelect.value = false
        _selectedItems.value = emptyList()
    }

    // 切换单项选中状态
    fun toggleSelectItem(item: FileTransferItem) {
        if (item.sourceDownloadId != null) return
        val current = _selectedItems.value
        _selectedItems.value = if (current.any { it.id == item.id }) {
            current.filter { it.id != item.id }
        } else {
            current + item
        }
        // 如果全部取消选中，退出多选模式
        if (_selectedItems.value.isEmpty()) {
            _isMultiSelect.value = false
        }
    }

    // 全选
    fun selectAll() {
        _selectedItems.value = getFilteredAndSortedItems().filter { it.sourceDownloadId == null }
    }

    // 删除选中项
    fun deleteSelected() {
        val ids = _selectedItems.value.filter { it.sourceDownloadId == null }.map { it.id }
        exitMultiSelect()
        if (ids.isNotEmpty()) deleteDownloadHistory(ids)
    }

    companion object {
        private const val TAG = "FileTransferListVM"
    }
}

// ==================== 数据转换 ====================

/**
 * 后端下载状态 → 前端 FileTransferStatus
 */
internal fun mapDownloadStatus(status: String): FileTransferStatus {
    return when (status) {
        // 历史和 WS 事件没有本机任务句柄，不能据此推断仍在传输。
        "pending", "downloading" -> FileTransferStatus.UNCONFIRMED
        "completed" -> FileTransferStatus.COMPLETED
        "failed" -> FileTransferStatus.FAILED
        "cancelled" -> FileTransferStatus.CANCELLED
        else -> FileTransferStatus.UNCONFIRMED
    }
}

/**
 * ISO 时间字符串 → 毫秒时间戳
 */
private fun parseTimeToMillis(timeStr: String?): Long = parseServerTime(timeStr)

/**
 * 后端 DownloadHistoryItem → 前端 FileTransferItem
 */
private fun DownloadHistoryItem.toTransferItem(): FileTransferItem {
    val status = mapDownloadStatus(downloadStatus)
    return FileTransferItem(
        id = id.toInt(),
        name = fileName ?: "未知文件",
        size = fileSize ?: 0L,
        isDir = false,
        childrenCount = 0,
        progress = if (status == FileTransferStatus.COMPLETED) 1f else 0f,
        speed = downloadSpeed ?: 0L,
        status = status,
        // 路径只在本机的映射表里，服务端历史不带路径；本机没发起过的记录（别的设备、旧记录）找不到
        sourcePath = TransferPathStore.find(fileName ?: "", parseTimeToMillis(startedAt))?.remotePath ?: "",
        startTime = parseTimeToMillis(startedAt),
        endTime = parseTimeToMillis(completedAt).takeIf { it > 0 },
        errorMessage = if (status == FileTransferStatus.FAILED) "下载失败" else null
    )
}

// ==================== 数据类 ====================

data class FileTransferItem(
    val id: Int,
    val name: String,
    val size: Long,
    val isDir: Boolean,
    val childrenCount: Int,
    val progress: Float,
    val speed: Long,
    val status: FileTransferStatus,
    val sourcePath: String = "",
    val targetPath: String = "",
    val startTime: Long = System.currentTimeMillis(),
    val endTime: Long? = null,
    val errorMessage: String? = null,
    /** 活跃下载对应的 Controller downloadId；历史记录项为 null。用于操作转发回 Controller。 */
    val sourceDownloadId: String? = null,
    val historyId: Int? = null
)

enum class SortBy(val displayName: String) {
    TIME_DESC("时间 ↓"),
    TIME_ASC("时间 ↑"),
    NAME_ASC("名称 ↑"),
    NAME_DESC("名称 ↓"),
    SIZE_ASC("大小 ↑"),
    SIZE_DESC("大小 ↓")
}
