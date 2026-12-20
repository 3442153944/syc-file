// ui/viewModel/files/FileUploadViewModel.kt
package com.sunyuanling.filesync.ui.viewModel.files

import android.app.Application
import android.net.Uri
import android.provider.OpenableColumns
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.sunyuanling.filesync.api.file.FileApi
import com.sunyuanling.filesync.api.file.UploadSpace
import com.sunyuanling.filesync.util.UploadStaging
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.NonCancellable
import kotlin.coroutines.coroutineContext
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import java.io.File
import java.util.UUID
import org.json.JSONObject
import kotlinx.coroutines.flow.first
import com.sunyuanling.filesync.core.TransferBackend

// 首页返回栈是登录后的共享作用域，离开上传页时保留任务，退出账号后自动清理。
@androidx.compose.runtime.Composable
fun sharedUpload(controller: androidx.navigation.NavController): FileUploadViewModel {
    val entry = androidx.compose.runtime.remember(controller) {
        controller.getBackStackEntry(com.sunyuanling.filesync.router.HomeDestination)
    }
    return androidx.lifecycle.viewmodel.compose.viewModel(viewModelStoreOwner = entry)
}

class FileUploadViewModel(app: Application) : AndroidViewModel(app) {
    private val _lastResult = MutableStateFlow<String?>(null)
    val lastResult: StateFlow<String?> = _lastResult

    private val _uploadState = MutableStateFlow<UploadState>(UploadState.Idle)
    val uploadState: StateFlow<UploadState> = _uploadState

    private val _selectedFiles = MutableStateFlow<List<UploadFileInfo>>(emptyList())
    val selectedFiles: StateFlow<List<UploadFileInfo>> = _selectedFiles

    private val _currentUploadProgress = MutableStateFlow<UploadProgress?>(null)
    val currentUploadProgress: StateFlow<UploadProgress?> = _currentUploadProgress

    private var spaceJob: Job? = null

    // 此协程只负责提交和观察，退出页面不会取消已进入后台的任务。
    private val batch = linkedMapOf<String, UploadFileInfo>()
    private var uploadJob: Job? = null
    private val stagingRoot get() = File(getApplication<Application>().noBackupFilesDir, "client_core/upload-selection")
    private var importJob: Job? = null
    private val _importing = MutableStateFlow(false)
    val importing: StateFlow<Boolean> = _importing
    private val _space = MutableStateFlow<UploadSpace?>(null)
    val space: StateFlow<UploadSpace?> = _space
    private val _spaceError = MutableStateFlow<String?>(null)
    val spaceError: StateFlow<String?> = _spaceError

    init {
        refreshUploadSpace()
    }

    fun refreshUploadSpace() {
        if (spaceJob?.isActive == true) return
        spaceJob = viewModelScope.launch { readSpace() }
    }

    private suspend fun readSpace(): UploadSpace? {
        _spaceError.value = null
        val result = FileApi.uploadSpace()
        coroutineContext.ensureActive()
        val current = result.getOrNull()?.data
        _space.value = current
        _spaceError.value = when {
            result.isFailure -> "读取上传空间失败，请检查网络后重试"
            current == null -> "尚未分配上传空间，请联系管理员"
            !current.enabled || current.frozen -> "上传空间已停用或到期"
            current.defaultPath.isBlank() -> "上传位置尚未配置，请联系管理员"
            else -> null
        }
        return current.takeIf { _spaceError.value == null }
    }

    fun importFiles(uris: List<Uri>) {
        if (uris.isEmpty() || importJob?.isActive == true || uploadJob?.isActive == true) return
        importJob = viewModelScope.launch {
            _uploadState.value = UploadState.Idle
            _importing.value = true
            var pending: File? = null
            try {
                for (uri in uris) {
                    val imported = withContext(Dispatchers.IO) {
                        val resolver = getApplication<Application>().contentResolver
                        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                            if (cursor.moveToFirst()) cursor.getString(0) else null
                        } ?: "file"
                        val jobContext = coroutineContext
                        val copy = resolver.openInputStream(uri)?.use { input ->
                            UploadStaging.copy(stagingRoot, name, input) { jobContext.ensureActive() }
                        } ?: error("无法读取所选文件")
                        pending = copy
                        UploadFileInfo(uri, name, copy.absolutePath, copy.length(), resolver.getType(uri))
                    }
                    _selectedFiles.value += imported
                    pending = null
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                _uploadState.value = UploadState.Error("无法导入文件，请检查文件访问权限和设备剩余空间")
            } finally {
                withContext(NonCancellable + Dispatchers.IO) {
                    pending?.let { UploadStaging.remove(stagingRoot, it.absolutePath) }
                }
                _importing.value = false
            }
        }
    }

    fun removeFile(file: UploadFileInfo) {
        if (uploadJob?.isActive == true || _importing.value) return
        _selectedFiles.value = _selectedFiles.value.filter { it.path != file.path }
        viewModelScope.launch(Dispatchers.IO) { UploadStaging.remove(stagingRoot, file.path) }
    }

    fun clearFiles() {
        if (uploadJob?.isActive == true || _importing.value) return
        val old = _selectedFiles.value
        _selectedFiles.value = emptyList()
        viewModelScope.launch(Dispatchers.IO) { old.forEach { UploadStaging.remove(stagingRoot, it.path) } }
    }

    fun uploadFiles() {
        if (_importing.value) return
        _spaceError.value?.let { _uploadState.value = UploadState.Error(it); return }
        if (_selectedFiles.value.isEmpty()) {
            _uploadState.value = UploadState.Error("请选择要上传的文件")
            return
        }
        // 已有上传在跑，忽略再次触发
        if (uploadJob?.isActive == true) return
        val files = _selectedFiles.value.toList()

        uploadJob = viewModelScope.launch {
            _uploadState.value = UploadState.Uploading
            // 共享页面可能已长时间驻留。每批按服务端的最新规则确定位置。
            spaceJob?.join()
            val current = readSpace()
            if (current == null) {
                _uploadState.value = UploadState.Idle
                return@launch
            }
            val destination = normalizePath(current.defaultPath)
            batch.clear()
            var rejected = 0
            for (file in files) {
                ensureActive()
                val id = UUID.randomUUID().toString()
                try {
                    // Binder 已确认的暂存文件归后台管理，防止界面重建时误删。
                    withContext(NonCancellable) {
                        withContext(Dispatchers.IO) {
                            TransferBackend.call("transfer_add", JSONObject()
                                .put("id", id).put("kind", "upload")
                                .put("path", file.path).put("name", file.name)
                                .put("remote", destination).put("total", file.size))
                        }
                        batch[id] = file
                        _selectedFiles.value = _selectedFiles.value - file
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    rejected++
                }
            }
            var succeeded = 0
            if (batch.isNotEmpty()) {
                // 快照不再包含已移除的终态任务。记录本批见过的编号与成功结果，
                // 防止用户清理历史后其他文件完成了，页面仍等待已删除的任务。
                val seen = mutableSetOf<String>()
                val completed = mutableSetOf<String>()
                TransferBackend.tasks.first { tasks ->
                    val rows = tasks.associateByTo(mutableMapOf()) { it.optString("id") }
                    val entries = batch.entries.toList()
                    val running = entries.firstOrNull { rows[it.key]?.optString("state") == "running" }
                        ?: entries.firstOrNull { rows[it.key]?.optString("state") in setOf("paused", "queued") }
                    // 特别小的文件可能在首次收到快照前已完成并被清理。
                    // 仅在页面准备结束观察时向后台核对未知编号，不能将旧快照当成删除。
                    if (running == null) {
                        for ((id, _) in entries) {
                            if (id in seen || id in rows) continue
                            val page = withContext(Dispatchers.IO) {
                                runCatching {
                                    TransferBackend.call("transfer_list", JSONObject().put("id", id))
                                }.getOrNull()
                            } ?: return@first false
                            val item = page.getJSONArray("tasks").optJSONObject(0)
                            if (item == null) seen += id else rows[id] = item
                            if (item?.optString("state") in setOf("running", "queued", "paused")) break
                        }
                    }
                    if (running != null) {
                        val row = rows.getValue(running.key)
                        val total = row.optLong("total", running.value.size)
                        val sent = row.optLong("done")
                        _currentUploadProgress.value = UploadProgress(
                            running.value.name, entries.indexOf(running) + 1, entries.size,
                            if (total > 0) (sent.toFloat() / total).coerceIn(0f, 1f) else 0f,
                            sent, total
                        )
                    }
                    entries.forEach { (id, _) ->
                        val row = rows[id] ?: return@forEach
                        seen += id
                        if (row.optString("state") == "completed") completed += id
                    }
                    succeeded = completed.size
                    entries.all { (id, _) ->
                        val row = rows[id]
                        if (row == null) id in seen
                        else row.optString("state") in setOf("completed", "failed", "cancelled")
                    }
                }
            }
            val failed = rejected + batch.size - succeeded
            batch.clear()
            _currentUploadProgress.value = null
            _lastResult.value = if (failed == 0) "已上传 $succeeded 个文件"
                else "成功 $succeeded 个，未完成 $failed 个，请查看传输列表"
            _uploadState.value = if (failed == 0) UploadState.Success(succeeded)
                else UploadState.PartialSuccess(succeeded, failed)
            refreshUploadSpace()
        }
    }

    /** 用户显式取消才通知后台，中途离开页面只结束观察。 */
    fun cancelUpload() {
        val current = uploadJob ?: return
        current.cancel()
        uploadJob = viewModelScope.launch {
            current.join()
            val ids = batch.keys.toList()
            withContext(Dispatchers.IO) {
                ids.forEach { id ->
                    runCatching { TransferBackend.call("transfer_cancel", JSONObject().put("id", id)) }
                }
            }
            batch.clear()
            _currentUploadProgress.value = null
            _uploadState.value = UploadState.Idle
            _lastResult.value = "已请求取消本批上传"
        }
    }

    fun resetState() {
        _uploadState.value = UploadState.Idle
    }

    override fun onCleared() {
        importJob?.cancel()
        uploadJob?.cancel()
        kotlinx.coroutines.CoroutineScope(Dispatchers.IO).launch {
            importJob?.join()
            uploadJob?.join()
            _selectedFiles.value.forEach { UploadStaging.remove(stagingRoot, it.path) }
        }
        super.onCleared()
    }

    /**
     * 标准化路径格式为正斜杠
     */
    private fun normalizePath(path: String): String {
        if (path.isEmpty()) return path
        return path.replace("\\", "/")
    }
}

data class UploadFileInfo(
    val uri: Uri,
    val name: String,
    val path: String,
    val size: Long,
    val mimeType: String?
)

data class UploadProgress(
    val fileName: String,
    val currentIndex: Int,
    val totalCount: Int,
    val progress: Float,
    /** 已发送字节（字节级进度；旧字段 progress 派生自此处）。 */
    val sentBytes: Long = 0,
    /** 总字节（可能等于 UploadFileInfo.size，秒传完成时直接置 totalSize）。 */
    val totalBytes: Long = 0
)

sealed class UploadState {
    data object Idle : UploadState()
    data object Uploading : UploadState()
    data class Success(val count: Int) : UploadState()
    data class PartialSuccess(val successCount: Int, val failCount: Int) : UploadState()
    data class Error(val message: String) : UploadState()
}
